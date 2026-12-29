//! Translate CLI arguments into existing simulation orders.

use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    State,
    Tick { ticks: u32 },
    BuildOptions,
    Placement { type_name: String, x: u16, y: u16 },
    PlacementHeld {
        type_name: String,
        #[serde(deserialize_with = "deserialize_held_id")]
        product: u64,
        x: u16,
        y: u16,
    },
    Cell { x: u16, y: u16 },
    View { rect: super::view::ViewRect },
    Quit,
    Order { order: Order },
    /// Diagnostic-only admission of the same native Deploy order.
    TracedDeploy {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    Move {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        x: u16,
        y: u16,
    },
    Stop {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
    },
    Attack {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        #[serde(deserialize_with = "deserialize_id")]
        target: u64,
    },
    AttackMove {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        x: u16,
        y: u16,
    },
    AttackCell {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        x: u16,
        y: u16,
    },
    Guard {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        x: u16,
        y: u16,
    },
    Deploy {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
    },
    Rally {
        x: u16,
        y: u16,
        #[serde(deserialize_with = "deserialize_ids")]
        producers: Vec<u64>,
    },
    Build {
        type_name: String,
    },
    CancelBuild {
        type_name: String,
        #[serde(default)]
        all: bool,
    },
    Place {
        type_name: String,
        x: u16,
        y: u16,
    },
    /// Spatial-only placement of a specific completed native product.
    PlaceHeld {
        type_name: String,
        #[serde(deserialize_with = "deserialize_held_id")]
        product: u64,
        x: u16,
        y: u16,
    },
    PlaceMobile {
        category: ProductionCategory,
    },
    Sell {
        #[serde(deserialize_with = "deserialize_id")]
        building: u64,
    },
    Repair {
        #[serde(deserialize_with = "deserialize_id")]
        building: u64,
    },
    Unload {
        #[serde(deserialize_with = "deserialize_id")]
        transport: u64,
    },
    Capture {
        #[serde(deserialize_with = "deserialize_id")]
        unit: u64,
        #[serde(deserialize_with = "deserialize_id")]
        building: u64,
    },
    SuperWeapon {
        type_name: String,
        x: u16,
        y: u16,
    },
}

// The spatial presentation protocol carries decimal text IDs so a JS
// gateway cannot round an identity. Keep legacy numeric orders compatible.
#[derive(Deserialize)]
#[serde(untagged)]
enum WireId {
    Number(u64),
    Text(String),
}
impl WireId {
    fn exact<E: serde::de::Error>(self) -> Result<u64, E> {
        match self {
            Self::Number(id) => Ok(id),
            Self::Text(text) => {
                let id = text.parse::<u64>().map_err(E::custom)?;
                if id.to_string() != text {
                    return Err(E::custom("noncanonical object ID"));
                }
                Ok(id)
            }
        }
    }
}
fn deserialize_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    WireId::deserialize(d)?.exact()
}
fn deserialize_held_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let text = String::deserialize(d)?;
    let id = WireId::Text(text).exact::<D::Error>()?;
    if id == 0 { return Err(serde::de::Error::custom("zero held product ID")); }
    Ok(id)
}
fn deserialize_ids<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
    Vec::<WireId>::deserialize(d)?.into_iter().map(WireId::exact).collect()
}

impl Order {
    /// An order the simulation admits nothing for. Native's own admission
    /// owner drops such an order; the CLI answers an error instead of
    /// queueing one that silently does nothing.
    pub(super) fn guarded_product(&self) -> Option<u64> {
        match self { Self::PlaceHeld { product, .. } => Some(*product), _ => None }
    }

    pub(super) fn rejects(&self) -> Option<&'static str> {
        match self {
            Self::Rally { producers, .. } if producers.is_empty() => {
                Some("a rally order needs at least one producer")
            }
            Self::PlaceMobile {
                category: ProductionCategory::Building | ProductionCategory::Defense,
            } => Some("place_mobile takes Infantry, Vehicle, Ship or Aircraft; use place for buildings"),
            _ => None,
        }
    }

    /// The objects an order names besides the ones it commands: the attack
    /// target and the building a capture works on.
    pub(super) fn referenced(&self) -> &[u64] {
        match self {
            Self::Attack { target, .. } => std::slice::from_ref(target),
            Self::Capture { building, .. } => std::slice::from_ref(building),
            _ => &[],
        }
    }

    pub(super) fn actors(&self) -> &[u64] {
        match self {
            Self::Move { unit, .. }
            | Self::Stop { unit }
            | Self::Attack { unit, .. }
            | Self::AttackMove { unit, .. }
            | Self::AttackCell { unit, .. }
            | Self::Guard { unit, .. }
            | Self::Deploy { unit }
            | Self::Capture { unit, .. } => std::slice::from_ref(unit),
            Self::Sell { building } | Self::Repair { building } => std::slice::from_ref(building),
            Self::Unload { transport } => std::slice::from_ref(transport),
            Self::Rally { producers, .. } => producers,
            _ => &[],
        }
    }

    pub(super) fn cell(&self) -> Option<(u16, u16)> {
        match *self {
            Self::Move { x, y, .. }
            | Self::AttackMove { x, y, .. }
            | Self::AttackCell { x, y, .. }
            | Self::Guard { x, y, .. }
            | Self::Rally { x, y, .. }
            | Self::Place { x, y, .. }
            | Self::PlaceHeld { x, y, .. }
            | Self::SuperWeapon { x, y, .. } => Some((x, y)),
            _ => None,
        }
    }

    pub(super) fn into_command(
        self,
        type_id: impl Fn(&str, bool) -> Result<InternedId, String>,
    ) -> Result<Command, String> {
        Ok(match self {
            Self::Move { unit, x, y } => Command::Move {
                entity_id: unit,
                target_rx: x,
                target_ry: y,
            },
            Self::Stop { unit } => Command::Stop { entity_id: unit },
            Self::Attack { unit, target } => Command::Attack {
                attacker_id: unit,
                target_id: target,
            },
            Self::AttackMove { unit, x, y } => Command::AttackMove {
                entity_id: unit,
                target: None,
                destination: Some(TargetKind::Cell(x, y)),
            },
            Self::AttackCell { unit, x, y } => Command::ForceAttackCell {
                attacker_id: unit,
                target_rx: x,
                target_ry: y,
            },
            Self::Guard { unit, x, y } => Command::Guard {
                entity_id: unit,
                target: Some(TargetKind::Cell(x, y)),
            },
            Self::Deploy { unit } => Command::DeployMcv { entity_id: unit },
            Self::Rally { x, y, producers } => Command::SetRally {
                rx: x,
                ry: y,
                producer_ids: producers,
            },
            Self::Build { type_name } => Command::QueueProduction {
                type_id: type_id(&type_name, false)?,
            },
            Self::CancelBuild { type_name, all } => Command::CancelProductionByType {
                type_id: type_id(&type_name, false)?,
                all,
            },
            Self::Place { type_name, x, y } | Self::PlaceHeld { type_name, x, y, .. } => Command::PlaceReadyBuilding {
                type_id: type_id(&type_name, false)?,
                rx: x,
                ry: y,
            },
            Self::PlaceMobile { category } => Command::PlaceProducedMobile { category },
            Self::Sell { building } => Command::SellBuilding {
                entity_id: building,
            },
            Self::Repair { building } => Command::ToggleRepair {
                entity_id: building,
            },
            Self::Unload { transport } => Command::UnloadPassengers {
                transport_id: transport,
            },
            Self::Capture { unit, building } => Command::CaptureBuilding {
                engineer_id: unit,
                target_building_id: building,
            },
            Self::SuperWeapon { type_name, x, y } => Command::LaunchSuperWeapon {
                sw_type_id: type_id(&type_name, true)?,
                target_rx: x,
                target_ry: y,
            },
        })
    }
}
