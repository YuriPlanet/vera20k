//! Background jobs whose one result a frame polls for: the online map
//! library's and the mod library's reads and the online login page's counts.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::Result;

use crate::util::time::{Duration, Instant};

/// Whether this build starts worker threads. The browser build does not, so
/// the browser uses asynchronous fetch for the login page counts.
pub const THREADS: bool = !cfg!(all(target_arch = "wasm32", target_os = "unknown"));

/// One worker thread whose result arrives on the receiver; `work` gets
/// `cancel`. `None` when the thread cannot start, or never can ([`THREADS`]).
pub fn spawn<T: Send + 'static>(
    name: &str,
    cancel: Arc<AtomicBool>,
    work: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
) -> Option<Receiver<Result<T>>> {
    if !THREADS {
        return None;
    }
    let (output, input) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = output.send(work(&cancel));
        })
        .ok()?;
    Some(input)
}

/// How long a failed read waits before its one retry in a visit.
const RETRY: Duration = Duration::from_secs(30);

/// A read that a page starts while it shows, tries once more when it fails,
/// and keeps the answer of.
pub enum Phase<T> {
    /// Not requested during this visit.
    NotStarted,
    Fetching {
        result: Receiver<Result<T>>,
        retried: bool,
    },
    /// The read failed; `retry_at` is the visit's one more try.
    Failed { retry_at: Option<Instant> },
    /// The answer arrived, or this run needs none: final.
    Ready,
}

impl<T> Default for Phase<T> {
    fn default() -> Self {
        Self::NotStarted
    }
}

impl<T> Phase<T> {
    /// Start the read once `wanted`, and hand over its answer when it is here.
    pub fn poll(
        &mut self,
        wanted: bool,
        start: impl FnOnce() -> Option<Receiver<Result<T>>>,
    ) -> Option<Result<T>> {
        let retried = match self {
            Self::NotStarted if wanted => false,
            Self::Failed { .. } if !wanted => {
                *self = Self::NotStarted;
                return None;
            }
            Self::Failed { retry_at: Some(at) } if Instant::now() >= *at => true,
            Self::Fetching { result, retried } => {
                let result = match result.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => {
                        Err(anyhow::anyhow!("the library worker stopped"))
                    }
                };
                *self = if result.is_ok() {
                    Self::Ready
                } else {
                    Self::failed(*retried)
                };
                return Some(result);
            }
            _ => return None,
        };
        *self = start().map_or(Self::Ready, |result| Self::Fetching { result, retried });
        None
    }

    fn failed(retried: bool) -> Self {
        Self::Failed {
            retry_at: (!retried).then(|| Instant::now() + RETRY),
        }
    }

    /// When to poll again: at `next_poll` while the read runs, at a failed
    /// one's retry while `wanted`.
    pub fn next(&self, next_poll: Instant, wanted: bool) -> Option<Instant> {
        match self {
            Self::Fetching { .. } => Some(next_poll),
            Self::Failed { retry_at } if wanted => *retry_at,
            _ => None,
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn a_failed_read_tries_once_more_in_the_visit() {
        assert!(matches!(
            Phase::<()>::failed(false),
            Phase::Failed { retry_at: Some(_) }
        ));
        assert!(matches!(
            Phase::<()>::failed(true),
            Phase::Failed { retry_at: None }
        ));
    }
}
