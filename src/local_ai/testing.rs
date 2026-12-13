//! Test helpers for the local AI: catalogue entries for test files, and a tiny text encoder
//! with random weights, saved as a models folder would hold it.

use sha2::{Digest, Sha256};

use super::catalogue::{File, Model};

/// A catalogue entry for files written by a test, named as given, with each one's bytes.
pub fn model_of(files: &[(&str, &[u8])]) -> Model {
    let files: Vec<File> = files
        .iter()
        .map(|(name, bytes)| File {
            name: Box::leak(name.to_string().into_boxed_str()),
            what: "A test file",
            sha256: Box::leak(hex(bytes).into_boxed_str()),
            bytes: bytes.len() as u64,
        })
        .collect();
    Model {
        id: "test-model-1",
        task: "Tests",
        tier: 1,
        licence: "Apache-2.0",
        attribution: "Its authors",
        files: Box::leak(files.into_boxed_slice()),
    }
}

/// The SHA-256 of `bytes`, in lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(feature = "local-ai")]
pub use encoder::*;

#[cfg(feature = "local-ai")]
mod encoder {
    use helicon_models::{Pooling, Positions, TextEncoderConfig};
    use sqlx::SqlitePool;

    use super::super::catalogue::Model;
    use super::model_of;

    const TOKENIZER: &[u8] = include_bytes!("tiny-tokenizer.json");

    /// A tiny encoder with random weights, of the kind Granite is (XLM-RoBERTa positions, the
    /// first token's vector).
    pub fn tiny() -> TextEncoderConfig {
        TextEncoderConfig {
            vocab_size: 40,
            hidden_size: 16,
            layers: 2,
            heads: 4,
            intermediate_size: 32,
            max_positions: 24,
            type_vocab_size: 2,
            layer_norm_eps: 1e-12,
            padding_id: 1,
            positions: Positions::Roberta,
            pooling: Pooling::Cls,
            query_prefix: "",
            passage_prefix: "",
        }
    }

    /// A folder holding a tiny encoder's weights and tokenizer, and its catalogue entry.
    pub fn folder() -> (tempfile::TempDir, Model) {
        let dir = tempfile::tempdir().unwrap();
        let weights = dir.path().join("test-model-1.bpk");
        tiny()
            .init(&burn::tensor::Device::flex())
            .save(&weights)
            .unwrap();
        std::fs::write(dir.path().join("test-model-1-tokenizer.json"), TOKENIZER).unwrap();
        let weights = std::fs::read(&weights).unwrap();
        let model = model_of(&[
            ("test-model-1.bpk", &weights),
            ("test-model-1-tokenizer.json", TOKENIZER),
        ]);
        (dir, model)
    }

    pub async fn turn_on(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO settings (name, value, updated_at) VALUES ('MELETE_LOCAL_AI', 'on', 0)",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    /// A byte-level BPE tokenizer of RoBERTa's kind with no merges: a token for each byte, and
    /// the start, padding and end tokens.
    pub fn roberta_tokenizer() -> Vec<u8> {
        use serde_json::{Map, json};
        let mut vocab = Map::new();
        for (id, name) in ["<s>", "<pad>", "</s>"].iter().enumerate() {
            vocab.insert((*name).to_owned(), json!(id));
        }
        // GPT-2's byte to character map: printable bytes are themselves, the rest from 256 on.
        let printable = |b: u8| matches!(b, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF);
        let mut shifted = 0_u32;
        for byte in 0..=u8::MAX {
            let c = if printable(byte) {
                char::from(byte)
            } else {
                shifted += 1;
                char::from_u32(255 + shifted).unwrap()
            };
            vocab.insert(c.to_string(), json!(3 + u32::from(byte)));
        }
        let added: Vec<_> = ["<s>", "<pad>", "</s>"]
            .iter()
            .enumerate()
            .map(|(id, name)| json!({ "id": id, "content": name, "special": true }))
            .collect();
        let level = json!({"type": "ByteLevel", "add_prefix_space": false, "trim_offsets": true, "use_regex": true});
        serde_json::to_vec(&json!({
            "version": "1.0",
            "added_tokens": added,
            "normalizer": null,
            "pre_tokenizer": level,
            "decoder": level,
            "model": { "type": "BPE", "vocab": vocab, "merges": [] },
        }))
        .unwrap()
    }

    /// A models folder holding CLAP's description encoder with random weights and a
    /// [`roberta_tokenizer`], and its catalogue entry.
    pub fn description_folder() -> (tempfile::TempDir, Model) {
        let dir = tempfile::tempdir().unwrap();
        let weights = dir.path().join("test-model-1.bpk");
        helicon_models::DescriptionEncoder::init(&burn::tensor::Device::flex())
            .save(&weights)
            .unwrap();
        let tokenizer = roberta_tokenizer();
        std::fs::write(dir.path().join("test-model-1-tokenizer.json"), &tokenizer).unwrap();
        let weights = std::fs::read(&weights).unwrap();
        let model = model_of(&[
            ("test-model-1.bpk", &weights),
            ("test-model-1-tokenizer.json", &tokenizer),
        ]);
        (dir, model)
    }
}
