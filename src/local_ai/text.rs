//! The text encoder, made from the checked files of the models folder and run on the CPU on a
//! few threads of its own, so it never takes every core.

use std::fmt;
use std::path::Path;

use burn::tensor::Device;
use helicon_models::{TextEncoder, TextEncoderConfig, Tokens};

use super::catalogue::Model;
use super::files::{State, read_checked};

/// How many texts the encoder reads at once.
const BATCH: usize = 16;

/// A text encoder ready to turn text into vectors.
pub struct TextModel {
    encoder: TextEncoder,
    tokens: Tokens,
    passage_prefix: &'static str,
    query_prefix: &'static str,
    device: Device,
    threads: rayon::ThreadPool,
}

/// Why a text encoder couldn't be made.
#[derive(Debug)]
pub enum LoadError {
    /// One of its files isn't the catalogue's.
    File(&'static str, State),
    /// The files are the catalogue's, but the model couldn't be made from them.
    Model(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(name, state) => write!(f, "the model file {name} is {state:?}"),
            Self::Model(why) => write!(f, "the model couldn't be made: {why}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl TextModel {
    /// The encoder `config` describes, made from `model`'s files in `folder` (its weights,
    /// then its tokenizer), each checked first, and running on at most `threads` cores. The
    /// model's other files (its licence) must be there and checked too.
    ///
    /// # Errors
    ///
    /// When a file isn't the catalogue's, or the model can't be made from them.
    pub fn load(
        folder: &Path,
        model: &Model,
        config: &TextEncoderConfig,
        threads: usize,
    ) -> Result<Self, LoadError> {
        let mut read = Vec::with_capacity(model.files.len());
        for file in model.files {
            read.push(
                read_checked(folder, file).map_err(|state| LoadError::File(file.name, state))?,
            );
        }
        let mut read = read.into_iter();
        let (Some(weights), Some(tokenizer)) = (read.next(), read.next()) else {
            return Err(LoadError::Model(
                "the catalogue lists no weights or tokenizer".to_owned(),
            ));
        };
        let device = Device::flex();
        let encoder = config
            .load(weights, &device)
            .map_err(|e| LoadError::Model(e.to_string()))?;
        let tokens = Tokens::from_bytes(&tokenizer, config.longest())
            .map_err(|e| LoadError::Model(e.to_string()))?;
        let threads = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("local-ai-{i}"))
            .build()
            .map_err(|e| LoadError::Model(e.to_string()))?;
        Ok(Self {
            encoder,
            tokens,
            passage_prefix: config.passage_prefix,
            query_prefix: config.query_prefix,
            device,
            threads,
        })
    }

    /// One unit-length vector for each text a title is searched by, in the order given.
    /// Blocking: run it off the async threads.
    ///
    /// # Errors
    ///
    /// When a text can't be read into tokens, or the vectors can't be read back.
    pub fn embed_titles(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, helicon_models::Error> {
        self.embed(texts, self.passage_prefix)
    }

    /// One unit-length vector for each text as written, with no prefix, in the order given:
    /// how Helicon reads the texts its heads are trained on. Blocking: run it off the async
    /// threads.
    ///
    /// # Errors
    ///
    /// When a text can't be read into tokens, or the vectors can't be read back.
    pub fn embed_plain(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, helicon_models::Error> {
        self.embed(texts, "")
    }

    /// One vector for each of `texts`, each read after `prefix`, [`BATCH`] at a time.
    fn embed(
        &self,
        texts: &[String],
        prefix: &str,
    ) -> Result<Vec<Vec<f32>>, helicon_models::Error> {
        self.threads.install(|| {
            let mut vectors = Vec::with_capacity(texts.len());
            for batch in texts.chunks(BATCH) {
                let ids = batch
                    .iter()
                    .map(|text| self.tokens.ids(&format!("{prefix}{text}")))
                    .collect::<Result<Vec<_>, _>>()?;
                vectors.extend(self.encoder.encode(&ids, &self.device)?);
            }
            Ok(vectors)
        })
    }

    /// The unit-length vector of a search phrase. Blocking: run it off the async threads.
    ///
    /// # Errors
    ///
    /// When the phrase can't be read into tokens, or the vector can't be read back.
    pub fn embed_phrase(&self, phrase: &str) -> Result<Vec<f32>, helicon_models::Error> {
        self.threads.install(|| {
            let ids = self.tokens.ids(&format!("{}{phrase}", self.query_prefix))?;
            let mut vectors = self.encoder.encode(&[ids], &self.device)?;
            Ok(vectors.pop().unwrap_or_default())
        })
    }
}
