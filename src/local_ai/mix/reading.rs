//! Reading a description with the head: the description and any genre name not read before
//! go through the encoder together, then the head scores them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use burn::tensor::Device;
use helicon_models::MixRules;
use helicon_models::mix_rules::{self, Wish};
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use super::super::catalogue::Model;
use super::super::files::read_checked;
use super::super::search::Searcher;
use super::{Asked, History, Length};

/// The most genre names' vectors kept; past it they're made again as needed.
const MOST_KEPT: usize = 4096;

/// The loaded head, and the vectors of the genre names read so far.
pub struct Held {
    head: Arc<MixRules>,
    device: Device,
    genres: HashMap<String, Vec<f32>>,
}

/// What `description` asks of a mix over a library whose genres are `genres`, read by the
/// head `model` (in `slot` once loaded) from `searcher`'s encoder's vectors.
pub async fn read(
    slot: &Mutex<Option<Held>>,
    model: Model,
    (searcher, pool, folder): (&Searcher, &SqlitePool, &Path),
    description: &str,
    genres: &[String],
) -> anyhow::Result<Asked> {
    let encoder = searcher.encoder(pool, folder).await?;
    let mut held = slot.lock().await;
    if let Some(h) = held.as_mut()
        && h.genres.len() + genres.len() > MOST_KEPT
    {
        h.genres.clear();
    }
    let known = held.as_ref().map(|h| &h.genres);
    let mut texts = vec![description.to_owned()];
    texts.extend(
        genres
            .iter()
            .filter(|g| known.is_none_or(|k| !k.contains_key(*g)))
            .cloned(),
    );
    let read = tokio::task::spawn_blocking(move || {
        let vectors = encoder.embed_plain(&texts);
        (texts, vectors)
    });
    let (texts, vectors) = read.await?;
    let mut vectors = vectors?.into_iter();
    let phrase = vectors.next().unwrap_or_default();
    if held.is_none() {
        let (folder, width) = (folder.to_path_buf(), phrase.len());
        let loaded = tokio::task::spawn_blocking(move || load(&folder, &model, width)).await??;
        *held = Some(loaded);
    }
    let Some(held) = held.as_mut() else {
        anyhow::bail!("the mix-rules head wasn't kept");
    };
    held.genres.extend(texts.into_iter().skip(1).zip(vectors));
    let library: Vec<Vec<f32>> = genres
        .iter()
        .filter_map(|g| held.genres.get(g).cloned())
        .collect();
    if library.len() != genres.len() {
        anyhow::bail!("a genre name has no vector");
    }
    let (head, device) = (held.head.clone(), held.device.clone());
    let reading = tokio::task::spawn_blocking(move || {
        let names: Vec<&[f32]> = library.iter().map(Vec::as_slice).collect();
        head.read(&phrase, &names, &device)
    })
    .await??;
    Ok(asked(&reading.wish, genres))
}

/// The head `model` from `folder`, for vectors `width` wide: every file of it checked first,
/// the weights made from the bytes checked.
fn load(folder: &Path, model: &Model, width: usize) -> anyhow::Result<Held> {
    let mut read = Vec::with_capacity(model.files.len());
    for file in model.files {
        read.push(
            read_checked(folder, file)
                .map_err(|state| anyhow::anyhow!("the model file {} is {state:?}", file.name))?,
        );
    }
    let Some(weights) = read.into_iter().next() else {
        anyhow::bail!("the catalogue lists no weights for {}", model.id);
    };
    let device = Device::flex();
    let head = MixRules::load(width, weights, &device)?;
    Ok(Held {
        head: Arc::new(head),
        device,
        genres: HashMap::new(),
    })
}

/// The head's reading with its genres by name, from `names` in the order they were scored.
pub fn asked(wish: &Wish, names: &[String]) -> Asked {
    Asked {
        genres: wish
            .genres
            .iter()
            .filter_map(|&g| names.get(g).cloned())
            .collect(),
        length: match wish.length {
            mix_rules::Length::Any => None,
            mix_rules::Length::Under(m) => Some(Length::Under(m)),
            mix_rules::Length::Over(m) => Some(Length::Over(m)),
        },
        history: match wish.history {
            mix_rules::History::Any => None,
            mix_rules::History::Favourites => Some(History::Favourites),
            mix_rules::History::RarelyPlayed => Some(History::RarelyPlayed),
            mix_rules::History::NotLately => Some(History::NotLately),
            mix_rules::History::NeverPlayed => Some(History::NeverPlayed),
        },
    }
}
