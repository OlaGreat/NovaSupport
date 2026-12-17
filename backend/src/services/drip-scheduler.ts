import crypto from "crypto";
import { prisma } from "../db.js";
import { logger } from "../logger.js";
import { Metrics } from "../metrics.js";

const DRIP_BATCH_SIZE = 100;
// #1695: an unclaimed pending execution older than one weekly cycle is
// abandoned so a never-paying supporter cannot accumulate unbounded rows.
const PENDING_EXPIRY_MS = 7 * 24 * 60 * 60 * 1000;

export function addMonths(date: Date, months: number): Date {
  const result = new Date(date);
  const targetMonth = result.getMonth() + months;
  result.setMonth(targetMonth);
  // setMonth overflows into the next month when the day doesn't exist
  // there (e.g. Jan 31 + 1 month -> Mar 3). Clamp to the last day of
  // the target month instead.
  if (result.getMonth() !== ((targetMonth % 12) + 12) % 12) {
    result.setDate(0);
  }
  return result;
}

export async function processDueRecurringSupports(prismaClient = prisma, now = new Date()) {
  // #1695: expire stale pending executions up front. Completion endpoints only
  // accept the live pending row, so an abandoned one is safe to mark dead.
  const abandoned = await prismaClient.recurringSupportExecution.updateMany({
    where: { status: "pending", createdAt: { lt: new Date(now.getTime() - PENDING_EXPIRY_MS) } },
    data: { status: "abandoned" },
  });
  if (abandoned.count > 0) {
    logger.info({ count: abandoned.count }, "Expired stale pending recurring-support executions");
  }

  let cursor: string | undefined;

  do {
    const dueSupports = await prismaClient.recurringSupport.findMany({
      where: {
        status: "active",
        nextRunAt: { lte: now },
      },
      include: {
        profile: true,
        supporter: true,
      },
      take: DRIP_BATCH_SIZE,
      orderBy: { id: "asc" },
      ...(cursor ? { cursor: { id: cursor }, skip: 1 } : {}),
    });

    if (dueSupports.length === 0) break;

    for (const support of dueSupports) {
    try {
      // #608: supporterId is NULL when the supporter's account was deleted (SET NULL FK).
      // Mark the subscription cancelled so it stops appearing as due and so
      // the profile owner can see the cancellation in their dashboard. The
      // write is inside the per-item try so one failure cannot abort the
      // rest of the batch (#1498).
      if (!support.supporter) {
        await prismaClient.recurringSupport.update({
          where: { id: support.id },
          data: { status: "cancelled", cancelledAt: new Date() },
        });
        logger.info({ dripId: support.id, profileId: support.profileId }, "Recurring support cancelled: supporter account deleted");
        continue;
      }

      // Calculate nextRunAt based on frequency, advancing from now if stale
      let nextRunAt =
        support.frequency === "weekly"
          ? new Date(support.nextRunAt.getTime() + 7 * 24 * 60 * 60 * 1000)
          : addMonths(support.nextRunAt, 1);

      // If nextRunAt is still in the past, keep advancing until it's in the future (#1258)
      while (nextRunAt <= now) {
        nextRunAt =
          support.frequency === "weekly"
            ? new Date(nextRunAt.getTime() + 7 * 24 * 60 * 60 * 1000)
            : addMonths(nextRunAt, 1);
      }

      // #1695: never stack a second pending execution on a subscription whose
      // previous one is still unresolved; the DB partial-unique index below is
      // the hard backstop, this check keeps the common path rejection-free.
      const pendingCount = await prismaClient.recurringSupportExecution.count({
        where: { recurringSupportId: support.id, status: "pending" },
      });

      // Atomically create the execution and claim the subscription in a single
      // transaction so concurrent scheduler instances cannot double-process.
      await prismaClient.$transaction(async (transaction) => {
        if (pendingCount === 0) {
          await transaction.recurringSupportExecution.create({
            data: {
              recurringSupportId: support.id,
              status: "pending",
            },
          });
        }

        const claimed = await transaction.$executeRaw`
          UPDATE "RecurringSupport"
          SET "nextRunAt" = ${nextRunAt}
          WHERE id = ${support.id} AND "nextRunAt" <= ${now} AND "status" = 'active'
        `;

        if (claimed === 0) {
          throw new Error("Recurring support was already claimed");
        }
      });

      if (pendingCount > 0) {
        logger.warn({ dripId: support.id }, "Skipped recurring support execution creation: previous pending execution unresolved");
      }

      logger.info({
        dripId: support.id,
        profileId: support.profileId,
        amount: support.amount.toString(),
        assetCode: support.assetCode,
        assetIssuer: support.assetIssuer,
      }, "Processed due recurring support");
      Metrics.dripsProcessed();

    } catch (error) {
      logger.error({
        err: error,
        dripId: support.id,
      }, "Failed to process recurring support");
      Metrics.dripErrors();
    }
  }

    cursor = dueSupports.length === DRIP_BATCH_SIZE
      ? dueSupports[dueSupports.length - 1].id
      : undefined;
  } while (cursor !== undefined);
}

export type SchedulerHandle = {
  stop(): Promise<void>;
};

let dripInterval: ReturnType<typeof setInterval> | null = null;
let dripInFlight: Promise<void> | null = null;
let dripStopped = true;

function runDripSchedulerTick(): void {
  dripInFlight = processDueRecurringSupports()
    .catch((err) => {
      logger.error({ err }, "Error in processDueRecurringSupports run");
    })
    .finally(() => {
      dripInFlight = null;
    });
}

export function startDripScheduler(): SchedulerHandle {
  // Guard against re-entry: return handle to existing scheduler if already running
  if (dripInterval !== null && !dripStopped) {
    logger.warn("Drip scheduler already running, returning existing handle");
    return {
      async stop() {
        if (dripStopped) return;
        dripStopped = true;
        if (dripInterval) {
          clearInterval(dripInterval);
          dripInterval = null;
        }
        if (dripInFlight) {
          await dripInFlight;
        }
        logger.info("Drip scheduler stopped.");
      },
    };
  }

  if (process.env.DRIP_SCHEDULER_ENABLED === "true") {
    logger.info("Drip scheduler enabled. Starting...");
    dripStopped = false;
    
    // Initial run
    runDripSchedulerTick();
    
    // Then every 60 seconds
    dripInterval = setInterval(() => {
      if (!dripInFlight) {
        runDripSchedulerTick();
      }
    }, 60000);
  } else {
    logger.info("Drip scheduler disabled.");
  }

  return {
    async stop() {
      if (dripStopped) return;
      dripStopped = true;
      if (dripInterval) {
        clearInterval(dripInterval);
        dripInterval = null;
      }
      if (dripInFlight) {
        await dripInFlight;
      }
      logger.info("Drip scheduler stopped.");
    },
  };
}
