use serde::{Deserialize, Serialize};
use std::sync::Mutex;

const MAX_PENDING_DEEP_LINKS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DeepLinkAction {
    #[serde(rename_all = "camelCase")]
    Join {
        room_name: String,
        password: Option<String>,
        raw: String,
    },
    #[serde(rename_all = "camelCase")]
    Watch { match_id: String, raw: String },
    #[serde(rename_all = "camelCase")]
    Seed { share_code: String, raw: String },
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

/// Strictly parses a `vera20k://` deep link into a validated `DeepLinkAction`.
///
/// Supported forms:
/// - `vera20k://join/<room-name>[?key=<password>]`
/// - `vera20k://watch/<match-id>`
/// - `vera20k://seed/<VR1-...>`
pub fn parse_deep_link(raw: &str) -> Option<DeepLinkAction> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || has_control_chars(trimmed) {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("vera20k") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return None;
    }
    let action_host = parsed.host_str()?.to_ascii_lowercase();
    let raw_target = parsed.path().trim_start_matches('/').trim_end_matches('/');
    if raw_target.is_empty() || raw_target.contains('/') {
        return None;
    }
    let decoded = percent_decode_utf8(raw_target)?;
    let target = decoded.trim();
    if target.is_empty() || has_control_chars(target) {
        return None;
    }

    match action_host.as_str() {
        "join" => {
            if target.len() > 80 {
                return None;
            }
            let password = parsed.query_pairs().find_map(|(k, v)| {
                if k.eq_ignore_ascii_case("key") || k.eq_ignore_ascii_case("password") {
                    let pw = v.trim();
                    if !pw.is_empty() && pw.len() <= 64 && !has_control_chars(pw) {
                        Some(pw.to_string())
                    } else {
                        None
                    }
                } else {
                    None
                }
            });
            Some(DeepLinkAction::Join {
                room_name: target.to_string(),
                password,
                raw: trimmed.to_string(),
            })
        }
        "watch" => {
            let valid = (1..=128).contains(&target.len())
                && target
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'));
            if !valid {
                return None;
            }
            Some(DeepLinkAction::Watch {
                match_id: target.to_string(),
                raw: trimmed.to_string(),
            })
        }
        "seed" => {
            let upper = target.to_ascii_uppercase();
            let valid = (5..=64).contains(&upper.len())
                && upper.starts_with("VR1-")
                && upper
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return None;
            }
            Some(DeepLinkAction::Seed {
                share_code: upper,
                raw: trimmed.to_string(),
            })
        }
        _ => None,
    }
}

pub fn extract_deep_links_from_args<I, S>(args: I) -> Vec<DeepLinkAction>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter()
        .filter_map(|arg| {
            let s = arg.as_ref().trim();
            if s.as_bytes()
                .get(..10)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"vera20k://"))
            {
                parse_deep_link(s)
            } else {
                None
            }
        })
        .collect()
}

#[derive(Default)]
struct PendingDeepLinksInner {
    queue: Vec<DeepLinkAction>,
    frontend_ready: bool,
}

#[derive(Default)]
pub struct PendingDeepLinks {
    inner: Mutex<PendingDeepLinksInner>,
}

impl PendingDeepLinks {
    /// Queues a deep link while the frontend is still booting (`returns false`),
    /// or signals the caller to emit it directly once the frontend is ready (`returns true`).
    pub fn enqueue_or_should_emit(&self, action: DeepLinkAction) -> bool {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.frontend_ready {
                return true;
            }
            if guard.queue.len() >= MAX_PENDING_DEEP_LINKS {
                guard.queue.remove(0);
            }
            guard.queue.push(action);
            return false;
        }
        false
    }

    pub fn push_cold_start(&self, action: DeepLinkAction) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.queue.len() >= MAX_PENDING_DEEP_LINKS {
                guard.queue.remove(0);
            }
            guard.queue.push(action);
        }
    }

    /// Atomically drains cold-start deep links and marks the frontend ready to receive live events.
    pub fn take_all_and_mark_ready(&self) -> Vec<DeepLinkAction> {
        self.inner
            .lock()
            .map(|mut guard| {
                guard.frontend_ready = true;
                std::mem::take(&mut guard.queue)
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_deep_link_parses_join_watch_and_seed_with_percent_encoding() {
        let join = parse_deep_link("vera20k://join/Friday%20Night%204v4?key=secret99").unwrap();
        assert_eq!(
            join,
            DeepLinkAction::Join {
                room_name: "Friday Night 4v4".to_string(),
                password: Some("secret99".to_string()),
                raw: "vera20k://join/Friday%20Night%204v4?key=secret99".to_string(),
            }
        );

        let hash_room = parse_deep_link("VERA20K://join/%23lobby_eu").unwrap();
        assert_eq!(
            hash_room,
            DeepLinkAction::Join {
                room_name: "#lobby_eu".to_string(),
                password: None,
                raw: "VERA20K://join/%23lobby_eu".to_string(),
            }
        );

        let watch = parse_deep_link("vera20k://watch/match-2026_01:abc").unwrap();
        assert_eq!(
            watch,
            DeepLinkAction::Watch {
                match_id: "match-2026_01:abc".to_string(),
                raw: "vera20k://watch/match-2026_01:abc".to_string(),
            }
        );

        let seed = parse_deep_link("vera20k://seed/vr1-8p-snw-4242").unwrap();
        assert_eq!(
            seed,
            DeepLinkAction::Seed {
                share_code: "VR1-8P-SNW-4242".to_string(),
                raw: "vera20k://seed/vr1-8p-snw-4242".to_string(),
            }
        );
    }

    #[test]
    fn parse_deep_link_rejects_invalid_schemes_control_chars_and_bad_targets() {
        assert_eq!(parse_deep_link("https://vera20k.org/join/foo"), None);
        assert_eq!(parse_deep_link("vera20k://exec/calc.exe"), None);
        assert_eq!(parse_deep_link("vera20k://join/a/b"), None);
        assert_eq!(parse_deep_link("vera20k://join/room%00name"), None);
        assert_eq!(parse_deep_link("vera20k://join/room\nname"), None);
        assert_eq!(parse_deep_link("vera20k://watch/../../etc/passwd"), None);
        assert_eq!(parse_deep_link("vera20k://seed/NOTVR1-1234"), None);
        assert_eq!(parse_deep_link("vera20k://user@join/room"), None);
    }

    #[test]
    fn extract_deep_links_from_args_filters_regular_cli_flags() {
        let args = [
            "C:\\Users\\张三\\AppData\\Local\\VERA20k\\vera20k-desktop-launcher.exe",
            "/Applications/VERA 20 000 LAUNCHER.app/Contents/MacOS/vera20k-desktop-launcher",
            "--flag",
            "vera20k://seed/VR1-4P-TMP-9001",
            "vera20k://invalid/thing",
        ];
        let parsed = extract_deep_links_from_args(args);
        assert_eq!(parsed.len(), 1);
        assert!(matches!(&parsed[0], DeepLinkAction::Seed { share_code, .. } if share_code == "VR1-4P-TMP-9001"));
    }

    #[test]
    fn pending_deep_links_queues_before_ready_and_emits_only_after_ready() {
        let pending = PendingDeepLinks::default();
        let a1 = parse_deep_link("vera20k://seed/VR1-4P-TMP-1111").unwrap();
        let a2 = parse_deep_link("vera20k://seed/VR1-4P-TMP-2222").unwrap();

        assert!(!pending.enqueue_or_should_emit(a1.clone()));
        let drained = pending.take_all_and_mark_ready();
        assert_eq!(drained, vec![a1]);

        // After ready, new links signal direct emit and do not accumulate in the cold-start queue
        assert!(pending.enqueue_or_should_emit(a2));
        assert!(pending.take_all_and_mark_ready().is_empty());
    }
}
