#![no_std]
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env, String,
};

const LEDGERS_TO_LIVE: u32 = 100_000;
const LEDGERS_THRESHOLD: u32 = 50_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    // Input validation errors (1-99)
    ZeroAmount = 2,
    NegativeAmount = 3,
    EmptyMessage = 4,
    MessageTooLong = 5,
    InvalidAssetCode = 6,
    InvalidRecipient = 7,

    // Authorization errors (100-199)
    NotRecipient = 102,

    // Contract state errors (200-299)
    ContractPaused = 200,
    ContractNotInitialized = 201,
    AlreadyInitialized = 202,
    NoPendingAdmin = 203,
    UnauthorizedInitializer = 204,

    // Balance and transfer errors (300-399)
    InsufficientBalance = 300,
    InsufficientContractBalance = 301,
    WithdrawAmountExceedsBalance = 303,

    // Storage and data errors (400-499)
    RecipientNotFound = 402,
    ZeroBalance = 403,

    // Arithmetic errors (500-599)
    Overflow = 500,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    SupportCount,
    RecipientCount(Address),
    RecipientTotal(Address, Address), // (Recipient, Asset)
    Admin,
    ExpectedAdmin,
    PendingAdmin,
    Paused,
    SupporterSeen(Address, Address),
}

#[derive(Clone)]
#[contracttype]
pub struct SupportEvent {
    pub supporter: Address,
    pub recipient: Address,
    pub asset: Address,
    pub amount: i128,
    pub asset_code: String,
    pub message: String,
    pub timestamp: u64,
}

#[contract]
pub struct SupportPageContract;

#[contractimpl]
impl SupportPageContract {
    pub fn __constructor(e: Env, expected_admin: Address) {
        e.storage()
            .instance()
            .set(&DataKey::ExpectedAdmin, &expected_admin);
    }

    pub fn initialize(e: Env, admin: Address) -> Result<(), Error> {
        if e.storage().persistent().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }

        let expected_admin: Address = e
            .storage()
            .instance()
            .get(&DataKey::ExpectedAdmin)
            .ok_or(Error::ContractNotInitialized)?;
        if admin != expected_admin {
            return Err(Error::UnauthorizedInitializer);
        }

        admin.require_auth();

        e.storage().persistent().set(&DataKey::Admin, &admin);
        e.storage()
            .persistent()
            .extend_ttl(&DataKey::Admin, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);
        e.storage().persistent().set(&DataKey::Paused, &false);
        e.storage()
            .persistent()
            .extend_ttl(&DataKey::Paused, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);
        e.events().publish(
            (symbol_short!("init"), admin),
            e.ledger().timestamp(),
        );

        Ok(())
    }

    pub fn pause(e: Env) -> Result<(), Error> {
    let admin: Address = e
        .storage()
        .persistent()
        .get(&DataKey::Admin)
        .ok_or(Error::ContractNotInitialized)?;
    admin.require_auth();

    e.storage().persistent().set(&DataKey::Paused, &true);
    e.storage()
        .persistent()
        .extend_ttl(&DataKey::Paused, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

    e.events()
        .publish((symbol_short!("pause"), admin), e.ledger().timestamp());

    Ok(())
}

pub fn unpause(e: Env) -> Result<(), Error> {
    let admin: Address = e
        .storage()
        .persistent()
        .get(&DataKey::Admin)
        .ok_or(Error::ContractNotInitialized)?;
    admin.require_auth();

    e.storage().persistent().set(&DataKey::Paused, &false);
    e.storage()
        .persistent()
        .extend_ttl(&DataKey::Paused, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

    e.events()
        .publish((symbol_short!("unpause"), admin), e.ledger().timestamp());

    Ok(())
}
    pub fn support(
        e: Env,
        s: Address,
        r: Address,
        asset: Address,
        o: i128,
        c: String,
        m: String,
    ) -> Result<u32, Error> {
        s.require_auth();

        if s == r {
            return Err(Error::InvalidRecipient);
        }

        // Check if contract is initialized
        if !e.storage().persistent().has(&DataKey::Admin) {
            return Err(Error::ContractNotInitialized);
        }

        // Check if contract is paused
        let paused: bool = e
            .storage()
            .persistent()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        if paused {
            return Err(Error::ContractPaused);
        }
        if r == e.current_contract_address() {
            return Err(Error::InvalidRecipient);
        }

        // Validate amount
        if o < 0 {
            return Err(Error::NegativeAmount);
        }
        if o == 0 {
            return Err(Error::ZeroAmount);
        }

        // Validate message length (max 280 characters like Twitter)
        if m.len() == 0 {
            return Err(Error::EmptyMessage);
        }
        if m.len() > 280 {
            return Err(Error::MessageTooLong);
        }

        // Validate asset code
        if c.len() == 0 || c.len() > 12 {
            return Err(Error::InvalidAssetCode);
        }

        // Make all token queries before storage updates so a re-entrant token
        // cannot observe partially updated support state.
        let client = soroban_sdk::token::Client::new(&e, &asset);
        let token_symbol = client.symbol();
        if token_symbol.len() == 0 || token_symbol.len() > 12 || c != token_symbol {
            return Err(Error::InvalidAssetCode);
        }
        let supporter_balance = client.balance(&s);
        if supporter_balance < o {
            return Err(Error::InsufficientBalance);
        }
        let contract_balance_before = client.balance(&e.current_contract_address());

        // Effects: update all counters BEFORE the external token transfer (CEI)
        let st = e.storage().persistent();
        let ct: u32 = st.get(&DataKey::SupportCount).unwrap_or(0);
        let nct = ct.checked_add(1).ok_or(Error::Overflow)?;
        st.set(&DataKey::SupportCount, &nct);
        st.extend_ttl(&DataKey::SupportCount, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

        let seen_key = DataKey::SupporterSeen(r.clone(), s.clone());
        if !st.has(&seen_key) {
            let rct: u32 = st.get(&DataKey::RecipientCount(r.clone())).unwrap_or(0);
            let nrct = rct.checked_add(1).ok_or(Error::Overflow)?;
            st.set(&DataKey::RecipientCount(r.clone()), &nrct);
            st.set(&seen_key, &true);
        }
        st.extend_ttl(&seen_key, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);
        st.extend_ttl(
            &DataKey::RecipientCount(r.clone()),
            LEDGERS_THRESHOLD,
            LEDGERS_TO_LIVE,
        );

        let total_key = DataKey::RecipientTotal(r.clone(), asset.clone());
        let total: i128 = st.get(&total_key).unwrap_or(0);
        let new_total = total.checked_add(o).ok_or(Error::Overflow)?;
        st.set(&total_key, &new_total);
        st.extend_ttl(&total_key, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

        let tt = symbol_short!("support");
        let ev = SupportEvent {
            supporter: s.clone(),
            recipient: r.clone(),
            asset: asset.clone(),
            amount: o,
            asset_code: c,
            message: m,
            timestamp: e.ledger().timestamp(),
        };
        e.events().publish((tt,), ev);

        // Interaction: transfer tokens LAST (checks-effects-interactions)
        client.transfer(&s, &e.current_contract_address(), &o);
        let contract_balance_after = client.balance(&e.current_contract_address());
        let received = contract_balance_after
            .checked_sub(contract_balance_before)
            .ok_or(Error::Overflow)?;
        // Reject fee-on-transfer / rebasing tokens that deliver less than `o`,
        // keeping the shared asset pool solvent across all recipients.
        if received < o {
            return Err(Error::InsufficientContractBalance);
        }

        Ok(nct)
    }

    pub fn withdraw(
        e: Env,
        caller: Address,
        recipient: Address,
        asset: Address,
        amount: i128,
    ) -> Result<(), Error> {
        caller.require_auth();
        
        // Check if contract is initialized
        if !e.storage().persistent().has(&DataKey::Admin) {
            return Err(Error::ContractNotInitialized);
        }

        // Check if contract is paused
        let paused: bool = e.storage().persistent().get(&DataKey::Paused).unwrap_or(false);
        if paused {
            return Err(Error::ContractPaused);
        }
        
        // Only recipient can withdraw their funds
        if caller != recipient {
            return Err(Error::NotRecipient);
        }

        // Validate amount
        if amount < 0 {
            return Err(Error::NegativeAmount);
        }
        if amount == 0 {
            return Err(Error::ZeroAmount);
        }

        // Checks: call balance() on the (potentially untrusted) asset contract
        // here — at function entry, before any storage reads or writes — so that
        // a malicious token's re-entrant call into withdraw() finds no partially-
        // updated state to exploit.  This is the first and only external call
        // before the Effects block.
        let client = soroban_sdk::token::Client::new(&e, &asset);
        let contract_balance = client.balance(&e.current_contract_address());
        if contract_balance < amount {
            return Err(Error::InsufficientContractBalance);
        }

        let st = e.storage().persistent();
        let key = DataKey::RecipientTotal(recipient.clone(), asset.clone());

        // Distinguish a recipient the contract has never seen from a known
        // recipient whose balance has already been withdrawn to zero.
        if !st.has(&key) {
            return Err(Error::RecipientNotFound);
        }
        let balance: i128 = st.get(&key).unwrap_or(0);

        if balance == 0 {
            return Err(Error::ZeroBalance);
        }

        // Check if withdrawal amount exceeds available balance
        if amount > balance {
            return Err(Error::WithdrawAmountExceedsBalance);
        }

        // Effects: update storage BEFORE the external token transfer (CEI)
        let new_balance = balance.checked_sub(amount).ok_or(Error::Overflow)?;
        st.set(&key, &new_balance);
        st.extend_ttl(&key, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

        // Emit a withdraw event (including ledger timestamp for uniform indexing)
        e.events().publish(
            (symbol_short!("withdraw"), caller.clone(), asset.clone()),
            (amount, e.ledger().timestamp()),
        );

        // Interaction: transfer tokens LAST (checks-effects-interactions)
        client.transfer(&e.current_contract_address(), &recipient, &amount);

        Ok(())
    }

    pub fn support_count(e: Env) -> u32 {
        e.storage()
            .persistent()
            .get(&DataKey::SupportCount)
            .unwrap_or(0)
    }

    pub fn recipient_count(e: Env, r: Address) -> u32 {
        e.storage()
            .persistent()
            .get(&DataKey::RecipientCount(r))
            .unwrap_or(0)
    }

    pub fn get_recipient_total(e: Env, r: Address, asset: Address) -> i128 {
        e.storage()
            .persistent()
            .get(&DataKey::RecipientTotal(r, asset))
            .unwrap_or(0)
    }

    pub fn get_total_by_asset(e: Env, r: Address, asset: Address) -> i128 {
        Self::get_recipient_total(e, r, asset)
    }

    /// Initiate a two-step admin transfer. Only the current admin may propose.
    pub fn propose_admin(e: Env, new_admin: Address) -> Result<(), Error> {
        let admin: Address = e
            .storage()
            .persistent()
            .get(&DataKey::Admin)
            .ok_or(Error::ContractNotInitialized)?;
        admin.require_auth();

        e.storage()
            .persistent()
            .set(&DataKey::PendingAdmin, &new_admin);
        e.storage()
            .persistent()
            .extend_ttl(&DataKey::PendingAdmin, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);

        e.events().publish(
            (symbol_short!("adm_prop"), admin),
            (new_admin, e.ledger().timestamp()),
        );

        Ok(())
    }

    /// Complete a two-step admin transfer. Only the pending admin may accept.
    pub fn accept_admin(e: Env) -> Result<(), Error> {
        let pending: Address = e
            .storage()
            .persistent()
            .get(&DataKey::PendingAdmin)
            .ok_or(Error::NoPendingAdmin)?;
        pending.require_auth();

        e.storage().persistent().set(&DataKey::Admin, &pending);
        e.storage()
            .persistent()
            .extend_ttl(&DataKey::Admin, LEDGERS_THRESHOLD, LEDGERS_TO_LIVE);
        e.storage().persistent().remove(&DataKey::PendingAdmin);

        e.events().publish(
            (symbol_short!("adm_acc"), pending),
            e.ledger().timestamp(),
        );

        Ok(())
    }

    pub fn pending_admin(e: Env) -> Option<Address> {
        e.storage().persistent().get(&DataKey::PendingAdmin)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env, String};

    fn register_contract(e: &Env) -> (Address, Address) {
        let admin = Address::generate(e);
        let contract_id = e.register(SupportPageContract, (admin.clone(),));
        (contract_id, admin)
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #7)")]
    fn rejects_self_support() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let supporter = Address::generate(&e);
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &1_000_i128);
        client.initialize(&admin);

        client.support(
            &supporter,
            &supporter,
            &asset,
            &1_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Self support"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #204)")]
    fn rejects_initializer_other_than_deployment_admin() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, _) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        client.initialize(&Address::generate(&e));
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #6)")]
    fn rejects_asset_code_that_differs_from_token_symbol() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &1_000_i128);
        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1_000_i128,
            &String::from_str(&e, "NOTTHETOKEN"),
            &String::from_str(&e, "Mismatched token label"),
        );
    }

    #[test]
    fn tracks_total_amount_per_recipient() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_000_i128);

        client.initialize(&admin);

        let _ = client.support(
            &supporter,
            &recipient,
            &asset,
            &5_000_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "First support"),
        );
        let _ = client.support(
            &supporter,
            &recipient,
            &asset,
            &3_000_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Second support"),
        );

        // Verify support_count() returns the correct global count
        assert_eq!(client.support_count(), 2);
        assert_eq!(client.recipient_count(&recipient), 1);
        assert_eq!(
            client.get_total_by_asset(&recipient, &asset),
            8_000_000_i128
        );
        assert_eq!(client.get_recipient_total(&recipient, &asset), 8_000_000_i128);
    }

    #[test]
    fn keeps_totals_independent_per_recipient_and_asset() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient_one = Address::generate(&e);
        let recipient_two = Address::generate(&e);
        let asset_one = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let asset_two = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin_one = soroban_sdk::token::StellarAssetClient::new(&e, &asset_one);
        let token_admin_two = soroban_sdk::token::StellarAssetClient::new(&e, &asset_two);
        token_admin_one.mint(&supporter, &10_000_000_i128);
        token_admin_two.mint(&supporter, &10_000_000_i128);

        client.initialize(&admin);

        let _ = client.support(
            &supporter,
            &recipient_one,
            &asset_one,
            &4_000_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset_one).symbol(),
            &String::from_str(&e, "Support one"),
        );
        let _ = client.support(
            &supporter,
            &recipient_two,
            &asset_two,
            &7_000_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset_two).symbol(),
            &String::from_str(&e, "Support two"),
        );

        assert_eq!(
            client.get_total_by_asset(&recipient_one, &asset_one),
            4_000_000_i128
        );
        assert_eq!(
            client.get_total_by_asset(&recipient_two, &asset_two),
            7_000_000_i128
        );
    }

    #[test]
    fn successful_withdraw() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        // Initial support
        client.support(
            &supporter,
            &recipient,
            &asset,
            &10_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support"),
        );

        assert_eq!(client.get_total_by_asset(&recipient, &asset), 10_000_i128);
        assert_eq!(client.get_recipient_total(&recipient, &asset), 10_000_i128);

        // Withdraw half
        client.withdraw(&recipient, &recipient, &asset, &5_000_i128);

        assert_eq!(client.get_total_by_asset(&recipient, &asset), 5_000_i128);
        assert_eq!(client.get_recipient_total(&recipient, &asset), 5_000_i128);

        // Verify token balance of recipient
        let token_client = soroban_sdk::token::Client::new(&e, &asset);
        assert_eq!(token_client.balance(&recipient), 5_000_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #102)")] // Error::NotRecipient
    fn unauthorized_withdraw() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let attacker = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &10_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support"),
        );

        // Attacker tries to withdraw recipient's funds
        client.withdraw(&attacker, &recipient, &asset, &5_000_i128);
    }

    #[test]
    fn supporter_count_tracks_independently_per_recipient() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter_one = Address::generate(&e);
        let supporter_two = Address::generate(&e);
        let recipient_one = Address::generate(&e);
        let recipient_two = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter_one, &10_000_i128);
        token_admin.mint(&supporter_two, &10_000_i128);

        client.initialize(&admin);

        client.support(
            &supporter_one,
            &recipient_one,
            &asset,
            &1_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "For recipient one"),
        );
        client.support(
            &supporter_two,
            &recipient_two,
            &asset,
            &2_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "For recipient two"),
        );

        assert_eq!(client.recipient_count(&recipient_one), 1);
        assert_eq!(client.recipient_count(&recipient_two), 1);
    }

    #[test]
    fn supporter_count_returns_zero_for_unknown_recipient() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let never_supported = Address::generate(&e);

        assert_eq!(client.recipient_count(&never_supported), 0);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #200)")] // Error::ContractPaused
    fn support_fails_when_contract_is_paused() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.pause();

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Should be blocked"),
        );
    }

    #[test]
    fn support_succeeds_after_unpause() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.pause();
        client.unpause();

        let count = client.support(
            &supporter,
            &recipient,
            &asset,
            &1_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "After unpause"),
        );
        assert_eq!(count, 1);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #303)")] // Error::WithdrawAmountExceedsBalance
    fn over_withdraw() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &10_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support"),
        );

        // Fund the contract with more real tokens than the recipient's
        // recorded total, so the external balance() check (which now runs
        // first — see the reentrancy fix in #1040) passes and the withdrawal
        // is rejected for exceeding the *recorded* total, not the contract's
        // real token balance.
        token_admin.mint(&contract_id, &5_000_i128);

        // Try to withdraw more than the recorded total
        client.withdraw(&recipient, &recipient, &asset, &15_000_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #2)")] // Error::ZeroAmount
    fn support_with_zero_amount() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &0_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Zero amount support"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #3)")] // Error::NegativeAmount
    fn support_with_negative_amount() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &-1000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Negative amount support"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #5)")] // Error::MessageTooLong
    fn support_with_long_message() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        // Create a message longer than 280 characters
        let long_message = "a".repeat(281);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, &long_message),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #6)")] // Error::InvalidAssetCode
    fn support_with_empty_asset_code() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1000_i128,
            &String::from_str(&e, ""),
            &String::from_str(&e, "Support with empty asset code"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #201)")] // Error::ContractNotInitialized
    fn support_without_initialization() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        // Don't initialize the contract
        client.support(
            &supporter,
            &recipient,
            &asset,
            &1000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support without init"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #202)")] // Error::AlreadyInitialized
    fn double_initialization() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);


        client.initialize(&admin);
        // Try to initialize again
        client.initialize(&admin);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #402)")] // Error::RecipientNotFound
    fn withdraw_with_no_balance() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);

        client.initialize(&admin);

        // Fund the contract directly (bypassing support()) so the external
        // balance() check — which now runs first, see the reentrancy fix in
        // #1040 — passes, and the withdrawal is rejected because this
        // recipient has no recorded total, not because the contract lacks
        // real tokens.
        token_admin.mint(&contract_id, &1000_i128);

        // Try to withdraw without any support received
        client.withdraw(&recipient, &recipient, &asset, &1000_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #403)")] // Error::ZeroBalance
    fn withdraw_again_after_full_withdrawal_is_zero_balance_not_not_found() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &10_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support"),
        );

        // Withdraw everything, then withdraw again - this recipient is known
        // to the contract, so the second call must be ZeroBalance, not
        // RecipientNotFound.
        client.withdraw(&recipient, &recipient, &asset, &10_000_i128);

        // Fund the contract directly (bypassing support()) so the external
        // balance() check — which now runs first, see the reentrancy fix in
        // #1040 — passes, and the second withdrawal is rejected because this
        // recipient's recorded total is zero, not because the contract lacks
        // real tokens.
        token_admin.mint(&contract_id, &1_i128);
        client.withdraw(&recipient, &recipient, &asset, &1_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #301)")] // Error::InsufficientContractBalance
    fn withdraw_fails_when_contract_token_balance_is_below_recorded_total() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &1_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Support"),
        );

        // Inflate the recorded total beyond what the contract actually
        // holds in tokens, simulating the contract's own balance falling
        // below a recipient's recorded total.
        e.as_contract(&contract_id, || {
            e.storage().persistent().set(
                &DataKey::RecipientTotal(recipient.clone(), asset.clone()),
                &1_000_000_i128,
            );
        });

        client.withdraw(&recipient, &recipient, &asset, &1_000_000_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #4)")] // Error::EmptyMessage
    fn support_with_empty_message() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, ""),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #300)")] // Error::InsufficientBalance
    fn support_with_insufficient_balance() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &100_i128);

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &10_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "More than balance"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #2)")] // Error::ZeroAmount
    fn withdraw_zero_amount() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &5_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Setup support"),
        );

        client.withdraw(&recipient, &recipient, &asset, &0_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #3)")] // Error::NegativeAmount
    fn withdraw_negative_amount() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();

        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &5_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Setup support"),
        );

        client.withdraw(&recipient, &recipient, &asset, &-1000_i128);
    }

    #[test]
    #[should_panic]
    fn non_admin_cannot_unpause() {
        let e = Env::default();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);


        client.initialize(&admin);
        client.pause();
        // Auth not mocked for admin, so unpause should fail
        client.unpause();
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #201)")] // Error::ContractNotInitialized
    fn pause_without_initialization() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        client.pause();
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #201)")] // Error::ContractNotInitialized
    fn unpause_without_initialization() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        client.unpause();
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #201)")] // Error::ContractNotInitialized
    fn withdraw_without_initialization() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let recipient = Address::generate(&e);
        let asset = Address::generate(&e);

        client.withdraw(&recipient, &recipient, &asset, &1000_i128);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #6)")] // Error::InvalidAssetCode
    fn support_with_too_long_asset_code() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        client.support(
            &supporter,
            &recipient,
            &asset,
            &1000_i128,
            &String::from_str(&e, "TOOLONGASSETCO"),
            &String::from_str(&e, "Support with too-long asset code"),
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #200)")] // Error::ContractPaused
    fn withdraw_fails_when_contract_is_paused() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &10_000_i128);

        client.initialize(&admin);

        // Fund the recipient so withdraw has a balance
        client.support(
            &supporter,
            &recipient,
            &asset,
            &5_000_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Pre-withdraw support"),
        );

        client.pause();

        // Withdraw while paused must fail
        client.withdraw(&recipient, &recipient, &asset, &1_000_i128);
    }

    #[test]
    fn support_event_records_actual_asset_address() {
        use soroban_sdk::testutils::Events as _;
        use soroban_sdk::TryFromVal as _;

        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let supporter = Address::generate(&e);
        let recipient = Address::generate(&e);
        let asset = e
            .register_stellar_asset_contract_v2(admin.clone())
            .address();
        let token_admin = soroban_sdk::token::StellarAssetClient::new(&e, &asset);
        token_admin.mint(&supporter, &1_000_i128);

        client.initialize(&admin);
        client.support(
            &supporter,
            &recipient,
            &asset,
            &500_i128,
            &soroban_sdk::token::Client::new(&e, &asset).symbol(),
            &String::from_str(&e, "Event check"),
        );

        let all = e.events().all();
        let init_event = all
            .iter()
            .find(|(addr, topics, _)| {
                *addr == contract_id
                    && topics.len() == 2
                    && Address::try_from_val(&e, &topics.get(1).unwrap()).ok()
                        == Some(admin.clone())
            })
            .expect("initialization event not found");
        assert!(u64::try_from_val(&e, &init_event.2).is_ok());
        let support_ev = all
            .iter()
            .find(|(addr, _, data)| {
                *addr == contract_id && SupportEvent::try_from_val(&e, data).is_ok()
            })
            .expect("support event not found");
        let ev = SupportEvent::try_from_val(&e, &support_ev.2).unwrap();
        assert_eq!(ev.asset, asset);
        assert_eq!(ev.amount, 500_i128);
    }

    #[test]
    fn two_step_admin_rotation_transfers_authority() {
        let e = Env::default();
        e.mock_all_auths();
        let (contract_id, admin) = register_contract(&e);
        let client = SupportPageContractClient::new(&e, &contract_id);

        let next_admin = Address::generate(&e);

        client.initialize(&admin);

        client.propose_admin(&next_admin);
        assert_eq!(client.pending_admin(), Some(next_admin.clone()));

        client.accept_admin();
        assert_eq!(client.pending_admin(), None);

        // New admin can pause/unpause
        client.pause();
        client.unpause();
    }
}
