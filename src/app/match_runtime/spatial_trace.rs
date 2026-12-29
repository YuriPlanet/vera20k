// SPDX-License-Identifier: GPL-3.0-only
//! Opt-in diagnostics only. Never used to admit commands or authorize a write.
use serde_json::{Value, json};

const SCHEMA: &str = "vera20k.spatial.f1d.trace.v1";
fn valid_key(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InputKind { Left, DKey }

#[derive(Clone, Debug)]
struct Input {
    id: String,
    kind: InputKind,
}
#[derive(Clone, Debug)]
struct Selection {
    input: Input,
    actor: u64,
}

/// This is an evidence-run ID, NOT an authoritative match ID.
/// Legacy -SPAWN startup does not necessarily have an accepted L0 receipt.
#[derive(Default)]
pub(super) struct TraceState {
    session: Option<String>,
    prefix: String,
    next: u64,
    active: Option<Input>,
    selection: Option<Selection>,
}
#[derive(Clone, Debug)]
pub(super) struct TraceContext {
    session: String,
    trace: String,
    selection: Selection,
    deploy: Input,
    pub(super) client_order_id: u64,
}
impl TraceState {
    pub(super) fn new(session: Option<String>, generation: u64) -> Self {
        Self {
            session: session.filter(|s| valid_key(s)),
            prefix: format!("p{}-g{generation}", std::process::id()),
            next: 1,
            ..Self::default()
        }
    }
    pub(super) fn from_env(generation: u64) -> Self {
        Self::new(std::env::var("VERA20K_SPATIAL_TRACE_SESSION").ok(), generation)
    }
    pub(super) fn begin(&mut self, kind: InputKind) {
        self.active = None;
        if self.session.is_none() { return; }
        let Some(next) = self.next.checked_add(1) else { return; };
        let id = format!("{}-i{}", self.prefix, self.next);
        self.next = next;
        self.active = Some(Input { id, kind });
    }
    pub(super) fn end(&mut self) { self.active = None; }

    // A non-window selection change invalidates previously stored provenance.
    // This also handles empty/multi-selection; never claim a specific MCV
    // from a group, a replay, or a direct call to set_spatial_selection.
    pub(super) fn selected(&mut self, ids: &[u64]) {
        self.selection = match (self.active.as_ref(), ids) {
            (Some(input), [actor]) if input.kind == InputKind::Left && *actor != 0 =>
                Some(Selection { input: input.clone(), actor: *actor }),
            _ => None,
        };
    }
    pub(super) fn deploy(&mut self, actor: u64, ids: &[u64], client_order_id: u64)
        -> Option<TraceContext>
    {
        let session = self.session.clone()?;
        let selection = self.selection.clone()?;
        let deploy = self.active.as_ref()?;
        if ids.len() != 1 || ids.first() != Some(&actor) || selection.actor != actor || deploy.id == selection.input.id {
            return None;
        }
        // Only one generated deploy per window event may claim this context.
        let deploy = self.active.take()?;
        Some(TraceContext {
            session, trace: format!("{}-deploy", deploy.id),
            selection, deploy, client_order_id,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RenderCandidate {
    pub actor: u64,
    pub revision: u64,
    pub tick: u64,
    pub native_ticket: String,
}

impl TraceContext {
    pub(super) fn candidate(
        &self, picture: &super::super::spatial_replica::Replica, admission_tick: u64,
        sequence: u64, local_tick: u64,
    ) -> Option<RenderCandidate> {
        use super::super::spatial_replica::ActorId;
        if local_tick != 0 { return None; }
        let header = picture.header()?;
        let result = picture.trace_outcomes().iter().find(|r| {
            r.session_id == self.session && r.trace_id == self.trace
                && r.evidence_mode == "native_gui" && r.actor_id.0 == self.actor()
                && r.client_order_id == self.client_order_id.to_string()
                && r.admission_tick == admission_tick.to_string()
                && r.sequence == sequence.to_string()
        })?;
        let actor = picture.actors().get(&result.result_actor_id)?;
        if !actor.owned || actor.category != crate::map::entities::EntityCategory::Structure
            || picture.actors().contains_key(&ActorId(self.actor()))
        { return None; }
        Some(RenderCandidate { actor: actor.id.0, revision: header.revision,
            tick: header.tick, native_ticket: result.native_ticket.clone() })
    }

    pub(super) fn presented(&self, candidate: RenderCandidate) {
        let fields = json!({
            "verified":true, "revision":candidate.revision.to_string(),
            "replica_tick":candidate.tick.to_string(),
            "result_actor_id":candidate.actor.to_string(), "local_tick":"0",
            "native_ticket":candidate.native_ticket
        });
        // The accepted revision is observed earlier on the app thread. Emit
        // its evidence only when the same revision has an actual present.
        self.emit("verified_replica_applied", "client_replica", fields);
        self.emit("presentation_actor_observed", "client_render", json!({
            "presented":true, "revision":candidate.revision.to_string(),
            "replica_tick":candidate.tick.to_string(),
            "result_actor_id":candidate.actor.to_string(), "local_tick":"0",
            "native_ticket":candidate.native_ticket,
            "render_frame_id":format!("{}-r{}", self.trace, candidate.revision)
        }));
    }

    pub(super) fn actor(&self) -> u64 { self.selection.actor }
    fn base(&self, event: &str, source: &str) -> Value {
        json!({
            "schema": SCHEMA, "session_id": self.session, "trace_id": self.trace,
            "evidence_mode": "native_gui", "event": event, "source": source,
            "actor_id": self.actor().to_string(),
            "client_order_id": self.client_order_id.to_string(),
        })
    }
    fn row(&self, event: &str, source: &str, fields: Value) -> Value {
        let mut row = self.base(event, source);
        if let (Some(target), Some(fields)) = (row.as_object_mut(), fields.as_object()) {
            target.extend(fields.clone());
        }
        row
    }
    fn emit(&self, event: &str, source: &str, fields: Value) {
        log::info!("spatial_f1d_trace {}", self.row(event, source, fields));
    }
    pub(super) fn generated(&self) {
        // Stage 1 is emitted here retrospectively from the recorded real
        // window-event context: the actor was unknown at raw input ingress.
        self.emit("native_input_received", "gui_input",
            json!({"action":"select_mcv", "input_id":self.selection.input.id}));
        self.emit("selection_changed", "gui_selection",
            json!({"input_id":self.selection.input.id, "selected":true}));
        self.emit("native_command_generated", "gui_command", json!({
            "command":"DeployMcv", "input_id":self.deploy.id,
            "selection_input_id":self.selection.input.id,
            "action":match self.deploy.kind { InputKind::Left => "self_click", InputKind::DKey => "d_key" },
        }));
    }
    pub(super) fn submitted(&self, tick: u64) {
        self.emit("spatial_order_submitted", "client_transport", json!({
            "command":"DeployMcv", "accepted":true, "observed_tick":tick.to_string(),
        }));
    }
    pub(super) fn abort(&self) {
        self.emit("trace_aborted", "client_transport", json!({}));
    }
    pub(super) fn wire(&self) -> Value {
        json!({"session_id":self.session, "trace_id":self.trace,
            "evidence_mode":"native_gui", "actor_id":self.actor().to_string(),
            "client_order_id":self.client_order_id.to_string()})
    }
    pub(super) fn view_observed(&self, revision: u64, tick: u64, present: bool, local_tick: u64) {
        // This is deliberately NOT stage 6 or 7. Absence can mean out of
        // interest, and a new nearby yard is not proof of conversion.
        log::info!("spatial_f1d_view_observed {}", json!({
            "session_id":self.session, "trace_id":self.trace,
            "actor_id":self.actor().to_string(), "client_order_id":self.client_order_id.to_string(),
            "revision":revision.to_string(), "replica_tick":tick.to_string(),
            "original_actor_present":present, "local_tick":local_tick.to_string()
        }));
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn window_selection_and_distinct_deploy_are_required() {
        let mut s = TraceState::new(Some("run-1".into()), 1);
        s.selected(&[42]);
        s.begin(InputKind::DKey);
        assert!(s.deploy(42, &[42], 1).is_none());
        s.end();
        s.begin(InputKind::Left);
        s.selected(&[42]);
        assert!(s.deploy(42, &[42], 1).is_none());
        s.end();
        s.begin(InputKind::DKey);
        assert!(s.deploy(43, &[43], 1).is_none());
        let c = s.deploy(42, &[42], 1).unwrap();
        assert_eq!(c.wire()["actor_id"], "42");
        assert!(s.deploy(42, &[42], 2).is_none());
        s.end();
        s.selected(&[42]); // non-window mutation invalidates provenance
        s.begin(InputKind::Left);
        assert!(s.deploy(42, &[42], 2).is_none());
    }

    #[test]
    fn disabled_and_group_selection_never_trace() {
        let mut s = TraceState::new(Some("bad run".into()), 1);
        s.begin(InputKind::Left);
        s.selected(&[42]);
        s.end();
        s.begin(InputKind::DKey);
        assert!(s.deploy(42, &[42], 1).is_none());
        let mut s = TraceState::new(Some("run".into()), 1);
        s.begin(InputKind::Left);
        s.selected(&[42,43]);
        s.end();
        s.begin(InputKind::DKey);
        assert!(s.deploy(42, &[42], 1).is_none());
    }
}
