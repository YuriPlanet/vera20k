//! The house's wallet, owned by `HouseState`: its cash balance (House
//! `+0x30C`), the spending statistic (`+0x2DC`) and the score (`+0x54E8`).
//! Every writer goes through the money primitives here, each the one port of
//! its native function.
//!
//! Nothing in stock YR fills the House store (`+0x2FC`): GiveTiberium pays
//! cash, and `Added_To_Game @ 0x00502B83` merges a building's store
//! (`+0x33C`) that nothing filled either. The `Weeder=` deposit
//! (`0x004F9700`, called at `0x0073E48E`) writes the separate store
//! `+0x314`, kept here as [`Economy::give_weed`]. Raw native Save/Load
//! preserves these slots, so the empty-store boundary does not extend to
//! arbitrary native saves. The tools/house_money_oracle.py controls supply an
//! empty store and a finite native HouseType `IncomeMult`.
//!
//! Ares fills those stores (`Refinery.UseStorage`, Ares
//! `HouseClass_GiveTiberium_Storage @ 10024290`), so the wallet keeps them
//! (`sim::ares_tiberium_storage::AresTiberiumStorage`), empty unless the
//! game's money takes its Ares form (`RuleSet::ares_form`). The two arms
//! that read them are ported for it: Spend_Money's silo drain and
//! Available_Money's storage value. They run in every game and keep the
//! empty boundary while the stores are empty.
//!
//! `[Basic] FillSilos=` (`Fill_In_Data 0x00684F02..0x00684F7C`) pays through
//! GiveTiberium at a scenario's start (`sim::scenario_post_map`).
//!
//! Never depends on render/ui/audio/net (sim invariant #1). The wallet is
//! serialized and hashed.

use crate::sim::ares_tiberium_storage::AresTiberiumStorage;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};

/// Per-house wallet and statistics. There is no second house credit balance.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Economy {
    /// House `+0x30C`, the cash balance.
    credits: i32,
    /// House+1DC: the map's Credits read, scaled by100 before the campaign
    /// money adjustment. This baseline remains separate from the live wallet.
    #[serde(default)]
    scenario_credits: i32,
    /// House `+0x2DC`: the running total `Spend_Money` took.
    spent_credits: i32,
    /// House `+0x54E8`, the score: refinery deposits, kills and captures add
    /// to it, and the score screen reads it.
    score: i32,
    /// The House store (`+0x2FC`) and its buildings' stores, which only
    /// Ares fills; empty unless the money takes its Ares form.
    #[serde(default)]
    storage: AresTiberiumStorage,
    /// House `+0x314`: the weed store shared by the House's `Weeder=`
    /// buildings. `HouseClass::GiveWeed @ 0x004F9700` fills one request's
    /// slot one unit at a time until the total reaches `[General]
    /// WeedCapacity=` (Rules `+0x17D0`); a Weeder building's Tiberium pips
    /// read the total through `GetWeedStoragePercentage @ 0x004F9750`.
    /// Retail defines no `Weeder=` building, so the store stays empty there.
    #[serde(default)]
    weed_storage: [i64; 4],
}

impl Economy {
    /// A wallet holding `credits`: `HouseClass::Set_Credits_And_Color @
    /// 0x004FCE00` seeds the balance of a new house. RESIDUAL (invisible): it
    /// also writes `+0x1DC` (`scenario_credits`), which stays 0 here for
    /// multiplayer houses; no live multiplayer path reads it.
    pub(crate) const fn new(credits: i32) -> Self {
        Self {
            credits,
            scenario_credits: 0,
            spent_credits: 0,
            score: 0,
            storage: AresTiberiumStorage::new(),
            weed_storage: [0; 4],
        }
    }

    /// The total in House `+0x314`, the sum `StorageClass::GetTotalAmount
    /// @ 0x006C9650` gives `GetWeedStoragePercentage`.
    pub fn weed_storage_total(&self) -> i64 {
        self.weed_storage
            .iter()
            .copied()
            .fold(0_i64, i64::saturating_add)
    }

    /// `HouseClass::GetWeedStoragePercentage @ 0x004F9750`: total over
    /// `[General] WeedCapacity=`, with an empty store answering zero. Native
    /// divides by the signed capacity as written; a zero or negative capacity
    /// is clamped to zero here so custom data cannot make the HUD read a
    /// non-finite value.
    pub fn weed_storage_percentage(&self, capacity: i32) -> f64 {
        let total = self.weed_storage_total();
        if total == 0 || capacity <= 0 {
            0.0
        } else {
            total as f64 / f64::from(capacity)
        }
    }

    /// `HouseClass::GiveWeed @ 0x004F9700`: add `amount` units of `slot` until
    /// the House's weed total reaches `capacity`. The native loop adds one
    /// unit at a time and stops when the capacity is met; integer amounts
    /// make `min(amount, free)` the same result. A non-positive amount,
    /// capacity or slot index adds nothing.
    pub fn give_weed(&mut self, amount: i32, slot: usize, capacity: i32) {
        if amount <= 0 || capacity <= 0 {
            return;
        }
        let total = self.weed_storage_total();
        let free = i64::from(capacity).saturating_sub(total).max(0);
        let add = i64::from(amount).min(free);
        if add == 0 {
            return;
        }
        let Some(stored) = self.weed_storage.get_mut(slot) else {
            return;
        };
        *stored = stored.saturating_add(add);
    }

    /// `StorageClass::RemoveAmount` on the House weed store: remove up to
    /// `amount` units, earliest slot first, and answer how many were removed.
    /// A non-positive request removes nothing.
    pub(crate) fn take_weed(&mut self, amount: i32) -> i32 {
        if amount <= 0 {
            return 0;
        }
        let mut left = i64::from(amount);
        let mut removed = 0_i64;
        for slot in &mut self.weed_storage {
            if left == 0 {
                break;
            }
            let take = (*slot).min(left);
            *slot -= take;
            left -= take;
            removed += take;
        }
        removed as i32
    }

    /// Ares' tiberium storage (`sim::ares_tiberium_storage`), empty unless
    /// the money takes its Ares form.
    pub(crate) fn ares_storage(&self) -> &AresTiberiumStorage {
        &self.storage
    }

    pub(crate) fn ares_storage_mut(&mut self) -> &mut AresTiberiumStorage {
        &mut self.storage
    }

    pub const fn credits(&self) -> i32 {
        self.credits
    }

    pub const fn spent_credits(&self) -> i32 {
        self.spent_credits
    }

    pub const fn score(&self) -> i32 {
        self.score
    }

    /// House ReadScenarioINI500B40 (0x00500BB9..0x00500C57): wrapping
    /// Credits*100 sets +1DC and the wallet. Apply the option0/2 delta and
    /// clamp signed values <=0 for admitted campaign players. Native uses
    /// PlayerControl here; authored lockstep campaigns admit role Houses.
    /// Later Basic.Player forcing does not rerun this reader. Executed
    /// controls: input_oracle/campaign_start --houses.
    pub(crate) fn initialize_scenario_credits(
        &mut self,
        raw_credits: i32,
        campaign_player_difficulty: Option<crate::sim::house_state::HouseDifficulty>,
        money_delta_easy: i32,
        money_delta_hard: i32,
    ) {
        self.scenario_credits = raw_credits.wrapping_mul(100);
        self.credits = self.scenario_credits;
        if let Some(difficulty) = campaign_player_difficulty {
            self.credits = match difficulty as i32 {
                0 => self.credits.wrapping_add(money_delta_easy),
                2 => self.credits.wrapping_add(money_delta_hard),
                _ => self.credits,
            }
            .max(0);
        }
    }

    pub const fn scenario_credits(&self) -> i32 {
        self.scenario_credits
    }

    /// `HouseClass::Available_Money @ 0x004F6990`: `ftol(storage value *
    /// IncomeMult + balance)`. For empty storage and finite native IncomeMult,
    /// this is exactly the retained signed balance for every i32 balance.
    /// Native saves and a nonfinite income remain outside the represented
    /// domain; the two consumed oracle controls use empty storage.
    ///
    /// When the money takes its Ares form the stored tiberium's value is
    /// added ([`AresTiberiumStorage::available_money`]). One body serves
    /// every game: only Ares fills the store, and an empty store leaves the
    /// balance, as above.
    pub fn available_money(&self) -> i32 {
        self.storage.available_money(self.credits)
    }

    /// `HouseClass::Add_Credits @ 0x004F9950..0x004F9962`: the complete body
    /// adds the signed argument to House+30C modulo2^32 and writes only that
    /// balance. No score/spending, timer, RNG, detach or callback side effect.
    pub fn add_credits(&mut self, amount: i32) {
        self.credits = self.credits.wrapping_add(amount);
    }

    /// EvadeClass::Do @0x004C6272..0x004C6285 calls Add_Credits and then
    /// adds the same signed amount to House+1DC. Score/spending stay unchanged.
    pub(crate) fn add_campaign_carry_over(&mut self, amount: i32) {
        self.add_credits(amount);
        self.scenario_credits = self.scenario_credits.wrapping_add(amount);
    }

    /// `HouseClass::Spend_Money @ 0x004F9790`. An amount the balance covers
    /// (signed `<=`) comes off it; otherwise the whole balance, even a
    /// negative one, is taken and zeroed, and the rest would drain the silos
    /// (`0x004F97DD..`, empty here). What was taken joins `+0x2DC`.
    ///
    /// When the money takes its Ares form that drain finds units
    /// (`AresTiberiumStorage::drain_for_spend`): the stored units it sells
    /// join what was taken, and the last unit's excess is the new balance.
    pub(crate) fn spend_money(&mut self, amount: i32) {
        let taken = if amount <= self.credits {
            self.credits = self.credits.wrapping_sub(amount);
            amount
        } else {
            let taken = std::mem::take(&mut self.credits);
            // Runs in every game: an empty store, which only Ares fills,
            // drains nothing and leaves the balance at 0.
            let (drained, change) = self.storage.drain_for_spend(amount.wrapping_sub(taken));
            self.credits = change;
            taken.wrapping_add(drained)
        };
        self.spent_credits = self.spent_credits.wrapping_add(taken);
    }

    /// The score's kill and capture awards: `TechnoClass::RecordKill @
    /// 0x0070300F` and `TechnoClass::ChangeOwner @ 0x007015D0` add to
    /// `+0x54E8`, wrapping.
    pub(crate) fn add_score(&mut self, points: i32) {
        self.score = self.score.wrapping_add(points);
    }

    /// A Wasm module's `SetScore` action (RFC 0001 appendix 5.3; VERA's own,
    /// no native body): `+0x54E8` takes the value.
    pub(crate) fn set_score(&mut self, score: i32) {
        self.score = score;
    }

    /// `HouseClass::Add_Tiberium_Credits @ 0x004F9610` for `amount` units
    /// of a tiberium: the stock GiveTiberium body, which its callers reach
    /// through `Simulation::tiberium_gift`. Each operation follows
    /// 4F9610..4F9664 in native PC53/chop order, with the caller's stored
    /// float amount and HouseType+148 income.
    /// The signed per-type Value is read at payment, not summed from cargo.
    /// Both sums include their prior integer before _ftol's low32 result.
    pub(crate) fn add_tiberium_credits(
        &mut self,
        value: i32,
        amount: NativeF32Bits,
        income: NativeF32Bits,
    ) {
        let amount = X87::load_f32(amount);
        self.score = X87::ftol_i32_low_masked(X87::add(
            X87::mul(amount, X87::load_i32(5)),
            X87::load_i32(self.score),
        ));
        self.credits = X87::ftol_i32_low_masked(X87::add(
            X87::mul(
                X87::mul(X87::load_i32(value), X87::load_f32(income)),
                amount,
            ),
            X87::load_i32(self.credits),
        ));
    }

    /// Recorded match rule on the actual stock refinery settlement only.
    /// The native deposit still owns ore score and country pricing. Scale
    /// its positive realized credit delta, never a generic credit write.
    pub(crate) fn add_stock_harvest_credits(
        &mut self,value:i32,amount:NativeF32Bits,income:NativeF32Bits,multiplier:u8,
    ) {
        let before=self.credits;
        self.add_tiberium_credits(value,amount,income);
        if multiplier>1 && self.credits>before {
            let realized=i64::from(self.credits)-i64::from(before);
            self.credits=(i64::from(self.credits)+realized*i64::from(multiplier-1))
                .min(i64::from(i32::MAX)) as i32;
        }
    }

    /// A captured or authored balance for a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_credits_for_test(&mut self, credits: i32) {
        self.credits = credits;
    }

    /// A captured or authored spending statistic for a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spent_for_test(&mut self, spent: i32) {
        self.spent_credits = spent;
    }

    /// A captured or authored score for a test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_score_for_test(&mut self, score: i32) {
        self.score = score;
    }
}

impl crate::sim::world::Simulation {
    /// A Wasm module's `SetScore` action: house `owner`'s score takes
    /// `score` (`Economy::set_score`). A house that is gone keeps none.
    pub fn set_house_score(&mut self, owner: crate::sim::intern::InternedId, score: i32) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.economy_mut().set_score(score);
        }
    }

    /// A Wasm module's `AddScore` action: `points` more on house `owner`'s
    /// score, wrapping as the kill and capture awards add
    /// (`Economy::add_score`).
    pub fn add_house_score(&mut self, owner: crate::sim::intern::InternedId, points: i32) {
        if let Some(house) = self.houses.get_mut(&owner) {
            house.economy_mut().add_score(points);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn rows(section: &str) -> Vec<Value> {
        let data: Value =
            serde_json::from_str(crate::test_fixture::text("tools/house_money_oracle.json"))
                .unwrap();
        data[section].as_array().unwrap().clone()
    }

    fn int(value: &Value) -> i32 {
        i32::try_from(value.as_i64().unwrap()).unwrap()
    }

    /// Historical oracle supplies already-stored floats from Python pack('f').
    /// INI reader narrowing is exercised separately through RuleSet.
    fn supplied_float(value: f64) -> NativeF32Bits {
        NativeF32Bits::from_bits((value as f32).to_bits())
    }

    #[test]
    fn original_raw_tiberium_credit_calls_match_wallet_and_score() {
        let corpus = crate::test_fixture::json("tools/spatial_oracle/refinery_income.json");
        let bits = |value: &Value| {
            NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
        };
        let rows = corpus["primitive_rows"].as_array().unwrap();
        assert_eq!(rows.len(), 191);
        for row in rows {
            let input = &row["input"];
            let mut wallet = Economy::new(int(&input["balance"]));
            wallet.set_score_for_test(int(&input["score"]));
            wallet.set_spent_for_test(7);
            wallet.add_tiberium_credits(
                int(&input["values"][input["slot"].as_u64().unwrap() as usize]),
                bits(&input["amount_bits"]),
                bits(&input["income_bits"]),
            );
            assert_eq!(
                (wallet.credits(), wallet.score(), wallet.spent_credits()),
                (
                    int(&row["output"]["balance"]),
                    int(&row["output"]["score"]),
                    int(&row["output"]["spent"]),
                ),
                "{}",
                input["name"]
            );
        }
    }

    #[test]
    fn spend_money_matches_the_original() {
        for row in rows("spend_money") {
            let mut wallet = Economy::new(int(&row["balance"]));
            wallet.set_spent_for_test(int(&row["spent"]));
            wallet.spend_money(int(&row["amount"]));
            let expected = &row["expected"];
            assert_eq!(
                (wallet.credits(), wallet.spent_credits()),
                (int(&expected["balance"]), int(&expected["spent"])),
                "{}",
                row["name"]
            );
        }
    }

    #[test]
    fn add_credits_matches_the_original() {
        for row in rows("add_credits") {
            let mut wallet = Economy::new(int(&row["balance"]));
            wallet.add_credits(int(&row["amount"]));
            assert_eq!(
                wallet.credits(),
                int(&row["expected"]["balance"]),
                "{}",
                row["name"]
            );
        }
    }

    #[test]
    fn add_tiberium_credits_matches_the_original() {
        for row in rows("add_tiberium_credits") {
            let mut wallet = Economy::new(int(&row["balance"]));
            wallet.set_score_for_test(int(&row["score"]));
            let bales = int(&row["bales"]);
            wallet.add_tiberium_credits(
                int(&row["value"]),
                supplied_float(f64::from(bales) * row["scale_ppm"].as_f64().unwrap() / 1e6),
                supplied_float(row["income_ppm"].as_f64().unwrap() / 1e6),
            );
            let expected = &row["expected"];
            assert_eq!(
                (wallet.credits(), wallet.score()),
                (int(&expected["balance"]), int(&expected["score"])),
                "{}",
                row["name"]
            );
        }
    }

    #[test]
    fn available_money_matches_the_original() {
        for row in rows("available_money") {
            let wallet = Economy::new(int(&row["balance"]));
            assert_eq!(
                wallet.available_money(),
                int(&row["expected"]),
                "{}",
                row["name"]
            );
        }
    }

    /// `GiveWeed` (`0x004F9700`) adds a request's slot one unit at a time
    /// until `WeedCapacity` is met; `GetWeedStoragePercentage` (`0x004F9750`)
    /// divides that total by the capacity and answers zero for an empty store.
    #[test]
    fn give_weed_caps_the_house_store_and_reports_its_percentage() {
        let mut wallet = Economy::new(0);
        wallet.give_weed(10, 0, 56);
        assert_eq!(wallet.weed_storage_total(), 10);
        assert_eq!(wallet.weed_storage_percentage(56), 10.0 / 56.0);

        // A second request fills its slot only up to the remaining free
        // capacity; the excess is lost, as the native loop stops at the cap.
        wallet.give_weed(50, 1, 56);
        assert_eq!(wallet.weed_storage_total(), 56);
        assert_eq!(wallet.weed_storage[0], 10);
        assert_eq!(wallet.weed_storage[1], 46);
        assert_eq!(wallet.weed_storage_percentage(56), 1.0);

        // A full store, a non-positive request, a bad slot or capacity add
        // nothing.
        wallet.give_weed(1, 2, 56);
        wallet.give_weed(0, 0, 56);
        wallet.give_weed(-5, 0, 56);
        wallet.give_weed(3, 4, 56);
        assert_eq!(wallet.weed_storage_total(), 56);

        let mut zero = Economy::new(0);
        zero.give_weed(5, 0, 0);
        assert_eq!(zero.weed_storage_total(), 0);

        let empty = Economy::new(0);
        assert_eq!(empty.weed_storage_percentage(0), 0.0);
        assert_eq!(empty.weed_storage_percentage(-1), 0.0);
    }

    #[test]
    fn take_weed_removes_earliest_slots_first_and_stops_at_the_total() {
        let mut wallet = Economy::new(0);
        wallet.give_weed(10, 0, 56);
        wallet.give_weed(20, 1, 56);

        assert_eq!(wallet.take_weed(0), 0);
        assert_eq!(wallet.take_weed(-3), 0);
        assert_eq!(wallet.weed_storage_total(), 30);

        assert_eq!(wallet.take_weed(12), 12);
        assert_eq!(wallet.weed_storage[0], 0);
        assert_eq!(wallet.weed_storage[1], 18);

        assert_eq!(wallet.take_weed(100), 18);
        assert_eq!(wallet.weed_storage_total(), 0);
        assert_eq!(wallet.take_weed(1), 0);
    }
}
