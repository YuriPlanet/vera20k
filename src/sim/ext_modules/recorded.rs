//! Apply recorded operations through the bot's normal host, never by granting
//! them the local player's authority or copying arbitrary command envelopes.
use super::*;

pub(super) fn deliver(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let inputs = sim.ext_modules_mut().recorded_bots_mut().take_inputs();
    if inputs.is_empty() {
        return;
    }
    // A seat can come back after a later one: too many waiting trigger firings
    // stop a bot before any runs, and triggers fire in the order they were
    // raised. The command step takes the orders seat by seat, as it does live.
    let mut orders = std::collections::BTreeMap::<u8, Vec<PendingOrder>>::new();
    for input in inputs {
        if let BotOperation::Stop { reason } = input.operation {
            orders.remove(&input.seat);
            sim.ext_modules_mut().recorded_bots_mut().stop(input.seat);
            sim.retire_ext_module_source(ModuleSource::Bot(input.seat), reason);
            continue;
        }
        let mut host = Host {
            sim,
            rules,
            overlay_registry,
            frame_effects: effects,
            rng: &mut SimRng::new(0),
            source: ModuleSource::Bot(input.seat),
            name: None,
            orders: orders.entry(input.seat).or_default(),
            rules_ini: None,
            read_batch: None,
        };
        let status = match input.operation {
            BotOperation::Order {
                house,
                kind,
                target,
                value,
                units,
            } => host.order(
                house,
                &Order {
                    kind,
                    target,
                    value,
                    units,
                },
            ),
            BotOperation::Set {
                reference,
                prop,
                value,
            } => {
                // Private trigger switches are never recorded. The host also
                // checks the house or object and validates its value.
                if !matches!(
                    property_name(prop),
                    Some(
                        "ControlDomains" | "InstantProduction" | "IgnorePrerequisites" | "Mission"
                    )
                ) {
                    host.sim
                        .ext_modules_mut()
                        .recorded_bots_mut()
                        .refuse("unsupported recorded property".into());
                    return;
                }
                host.set(reference, prop, value)
            }
            BotOperation::Action {
                kind,
                target,
                params,
                text,
            } => host.action(kind, target, &params, &text).map(|r| r.1),
            BotOperation::Stop { .. } => unreachable!("handled above"),
        };
        if !matches!(status, Ok(Status::Ok)) {
            sim.ext_modules_mut()
                .recorded_bots_mut()
                .refuse(format!("seat {}: {status:?}", input.seat));
            return;
        }
    }
    for issued in orders.values_mut() {
        sim.ext_modules_mut().recorded_bots_mut().issue(issued);
    }
}
