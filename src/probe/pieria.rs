//! Pieria probes use the existing library scan slot and deadline. The separate
//! comparison mode always keeps the ffprobe result. No database access here.
use super::*;
use std::collections::BTreeSet;
use std::time::Instant;

mod adapter;
pub(super) mod book;
pub(crate) mod checking;
pub(super) mod primary;
pub(crate) use primary::import_video;
pub(crate) mod source;
#[cfg(test)]
mod tests;
pub(crate) mod totals;

/// Cap source metadata independently of the larger keyframe list.
pub(crate) const MAX_REPORT: u64 = 8 * 1024 * 1024;
const MAX_FIELDS: usize = 32;

/// The optional local comparison executable. No PATH search for a program supplied by an admin.
pub(crate) fn comparison() -> Option<Arc<PathBuf>> {
    std::env::var_os("MELETE_PIERIA_COMPARE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(Arc::new)
}

/// The fixed outcomes safe to include in the comparison log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unavailable,
    TimedOut,
    Read,
    Unsupported,
    Rejected,
    OtherExit,
    TooLarge,
    Invalid,
}

impl Failure {
    fn from_code(code: Option<i32>) -> Self {
        match code {
            Some(3) => Self::Read,
            Some(4) => Self::Unsupported,
            Some(5) => Self::Rejected,
            _ => Self::OtherExit,
        }
    }
}

async fn candidate(program: &Path, file: &Path, budget: Duration) -> Result<Probed, Failure> {
    let bytes = source::report(program, file, budget).await?;
    let report = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
    adapter::decode(&report).map_err(|err| match err.is::<adapter::Unmapped>() {
        true => Failure::Unsupported,
        false => Failure::Invalid,
    })
}

// Only traverse Melete's own serialized structs. Map keys in raw file tags are arbitrary text.
fn differences(reference: &Probed, other: &Probed) -> Result<BTreeSet<String>, Failure> {
    let mut fields = BTreeSet::new();
    let model =
        |v: &Probed| serde_json::to_value((&v.info, &v.chapters)).map_err(|_| Failure::Invalid);
    let (a, b) = (model(reference)?, model(other)?);
    compare(&a[0], &b[0], "", &mut fields);
    compare(&a[1], &b[1], "chapters", &mut fields);
    Ok(fields)
}
fn compare(a: &Value, b: &Value, path: &str, fields: &mut BTreeSet<String>) {
    if fields.len() >= MAX_FIELDS || a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                let next = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match (x.get(key), y.get(key)) {
                    (Some(left), Some(right)) => compare(left, right, &next, fields),
                    _ => {
                        fields.insert(next);
                        if fields.len() >= MAX_FIELDS {
                            break;
                        }
                    }
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                fields.insert(format!("{path}.count"));
            }
            for (i, (l, r)) in x.iter().zip(y).enumerate() {
                compare(l, r, &format!("{path}[{i}]"), fields);
            }
        }
        _ => {
            fields.insert(path.to_owned());
        }
    }
}

/// Only field names from the mapped Melete structs may reach the log.
pub(super) async fn observe(program: &Path, file: &Path, reference: &Probed, elapsed: Duration) {
    let start = Instant::now();
    let answer = candidate(program, file, PROBE_TIMEOUT.saturating_sub(elapsed))
        .await
        .and_then(|other| differences(reference, &other));
    let ffprobe_ms = elapsed.as_millis() as u64;
    let pieria_ms = start.elapsed().as_millis() as u64;
    match answer {
        Ok(fields) if fields.is_empty() => {
            tracing::info!(ffprobe_ms, pieria_ms, "Pieria probe matched")
        }
        Ok(fields) => {
            tracing::info!(ffprobe_ms,pieria_ms,fields=?fields,"Pieria probe differed")
        }
        Err(reason) => tracing::info!(ffprobe_ms, pieria_ms, ?reason, "Pieria probe unavailable"),
    }
}
