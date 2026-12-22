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
    let mut prior = None;
    let mut orders = Vec::new();
    for input in inputs {
        if prior.is_some_and(|s| s > input.seat) {
            sim.ext_modules_mut()
                .recorded_bots_mut()
                .refuse("out of seat order".into());
            return;
        }
        if prior != Some(input.seat) {
            sim.ext_modules_mut().recorded_bots_mut().issue(&mut orders);
        }
        prior = Some(input.seat);
        if let BotOperation::Stop { reason } = input.operation {
            orders.clear();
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
            orders: &mut orders,
            rules_ini: None,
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
    sim.ext_modules_mut().recorded_bots_mut().issue(&mut orders);
}
