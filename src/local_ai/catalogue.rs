//! The models this version of Melete runs, and every file each is made of, as Helicon's
//! `models.toml` lists them at the commit `Cargo.toml` pins. A file is only loaded when it has
//! exactly this size and SHA-256.

use serde::Serialize;

/// One file of a model: its weights, its tokenizer or the text of its licence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct File {
    /// Its name in the models folder.
    pub name: &'static str,
    /// What it is.
    pub what: &'static str,
    /// Its SHA-256, in lower-case hex.
    pub sha256: &'static str,
    /// Its size in bytes.
    pub bytes: u64,
}

/// A model Melete runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Model {
    /// Its name and version, as Melete records what it made with it: `text-encoder-1`.
    pub id: &'static str,
    /// What it's for, in plain words.
    pub task: &'static str,
    /// The hardware it needs: 1 runs on any CPU, 2 wants a GPU.
    pub tier: u8,
    /// Its weights' licence, an SPDX identifier.
    pub licence: &'static str,
    /// Who made the weights it's made from, and how Helicon changed them.
    pub attribution: &'static str,
    /// Its weights first, then what's needed beside them.
    #[serde(skip)]
    pub files: &'static [File],
}

/// The text encoder: Granite Embedding 107M Multilingual, fine-tuned by Helicon on searches for
/// titles.
pub const TEXT_ENCODER: Model = Model {
    id: "text-encoder-1",
    task: "Text into vectors, for search by description, titles like one and picks",
    tier: 1,
    licence: "Apache-2.0",
    attribution: "Granite Embedding Team, IBM. Changed by Helicon: fine-tuned for eight rounds on searches for titles",
    files: &[
        File {
            name: "text-encoder-1.bpk",
            what: "Its weights",
            sha256: "19f3fee54e5f9446a3143ad64198f69807860c8e86a8c1f35d404676cfd0c93f",
            bytes: 213_700_352,
        },
        File {
            name: "text-encoder-1-tokenizer.json",
            what: "Its tokenizer",
            sha256: "7fc9e475f2ac473f070052d92b0c46ec2b91d9cd672935feb6fd837a65d33f78",
            bytes: 9_081_382,
        },
        File {
            name: "text-encoder-1-licence.txt",
            what: "The Apache License 2.0, its weights' licence",
            sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
            bytes: 11_358,
        },
    ],
};

/// Every model this version runs, in the order the Local AI page lists them.
pub const MODELS: [Model; 1] = [TEXT_ENCODER];
