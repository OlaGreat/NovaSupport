-- #1695: one live pending execution per subscription. Completion endpoints must
-- only fulfil the current pending row; abandoned ones are excluded here.
CREATE UNIQUE INDEX IF NOT EXISTS "RecurringSupportExecution_one_pending_key"
  ON "RecurringSupportExecution"("recurringSupportId")
  WHERE "status" = 'pending';

-- #1696: NULL issuers are distinct under the composite unique constraint, so
-- duplicate XLM rows (issuer IS NULL) were still possible. This partial index is
-- the effective per-(profile, code) guarantee for null-issuer assets.
CREATE UNIQUE INDEX IF NOT EXISTS "AcceptedAsset_profile_code_nullissuer_key"
  ON "AcceptedAsset"("profileId", "code")
  WHERE "issuer" IS NULL;

-- #1697: delivery history is listed by webhook and sorted by recency.
CREATE INDEX IF NOT EXISTS "WebhookDelivery_webhookId_createdAt_idx"
  ON "WebhookDelivery"("webhookId", "createdAt" DESC);

-- #1698: the scheduler understands only weekly and monthly; reject anything
-- else at the database, matching the AcceptedAsset safety-net precedent.
ALTER TABLE "RecurringSupport"
  ADD CONSTRAINT "RecurringSupport_frequency_allowed"
  CHECK ("frequency" IN ('weekly', 'monthly')) NOT VALID;
