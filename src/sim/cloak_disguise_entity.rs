//! The GameEntity methods of `cloak_disguise`.

use super::GameEntity;
use crate::sim::cloak_disguise_state::DisguiseRuntime;
use crate::sim::intern::InternedId;

impl GameEntity {
    /// Only a worn disguise can affect targeting or the displayed identity.
    /// The runtime also keeps timers and an earlier identity after it ends.
    #[inline]
    pub fn active_disguise(&self) -> Option<&DisguiseRuntime> {
        self.disguise_state().filter(|d| d.is_disguised())
    }

    /// vtable `+0xD0` `GetDisguiseHouse(skip_own)`: the house an observer
    /// reads off this object.
    /// - Unit `0x007465F0` and Infantry `0x005226C0` answer the owner when it
    ///   is allied with the current player (`0x004F9A50`) and `skip_own` is
    ///   false; otherwise the worn house (`+0x51C`), which Infantry replaces
    ///   with the current player's when NULL. So a Mirage worn as terrain
    ///   has none, a Spy always has one.
    /// - Building and Aircraft keep the Techno base (`0x0041BE70`): NULL.
    pub fn disguise_house(
        &self,
        skip_own: bool,
        current_player: Option<InternedId>,
        owner_allied_with_player: bool,
    ) -> Option<InternedId> {
        use crate::map::entities::EntityCategory;
        let worn = self.disguise_state().and_then(DisguiseRuntime::house);
        match self.category() {
            EntityCategory::Unit | EntityCategory::Infantry
                if owner_allied_with_player && !skip_own =>
            {
                Some(self.owner())
            }
            EntityCategory::Unit => worn,
            EntityCategory::Infantry => worn.or(current_player),
            EntityCategory::Structure | EntityCategory::Aircraft => None,
        }
    }
}
