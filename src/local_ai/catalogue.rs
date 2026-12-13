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

/// The mix-rules head: Helicon's own, reading the text encoder's vectors of a mix's description
/// and of the library's genre names into what the mix asks for.
pub const MIX_RULES: Model = Model {
    id: "mix-rules-1",
    task: "A mix description into the genres, years, song length and listening history it asks for",
    tier: 1,
    licence: "Apache-2.0",
    attribution: "Trained by Helicon on mix descriptions written by the open model Qwen3-30B-A3B-Instruct-2507 (Apache-2.0); runs beside text-encoder-1",
    files: &[
        File {
            name: "mix-rules-1.bpk",
            what: "Its weights",
            sha256: "34d9ba795092fa43497ea1e4e5fc075c1c9db94237e3e8d54188cd024b8b1b04",
            bytes: 409_108,
        },
        File {
            name: "mix-rules-1-licence.txt",
            what: "The Apache License 2.0, its weights' licence",
            sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
            bytes: 11_358,
        },
    ],
};

/// Speech to text: Whisper large-v3 turbo, for subtitles where a video has none.
pub const SPEECH_TO_TEXT: Model = Model {
    id: "speech-to-text-1",
    task: "Speech into timestamped text, in the language spoken, for subtitles",
    tier: 2,
    licence: "MIT",
    attribution: "Copyright (c) 2022 OpenAI. Changed by Helicon: converted to Burn at 16 bits",
    files: &[
        File {
            name: "speech-to-text-1.bpk",
            what: "Its weights",
            sha256: "e4a4f863ff92e09ba801d9910e27fbcdcf154689660ba8c798f14f565ad92fd5",
            bytes: 1_617_806_336,
        },
        File {
            name: "speech-to-text-1-tokenizer.json",
            what: "Its tokenizer",
            sha256: "297b13372ac43916285644fb9687add3cc62ee2a1adb60da3dc25cc94c1871fd",
            bytes: 2_710_337,
        },
        File {
            name: "speech-to-text-1-licence.txt",
            what: "The MIT licence, its weights' licence",
            sha256: "b5d65a59060e68c4ff940e1eddfa6f94b2d68fdf58ed7f4dd57721c997e35e9d",
            bytes: 1063,
        },
    ],
};

/// The small speech to text model: Whisper tiny, far quicker and far less accurate outside
/// English.
pub const SPEECH_TO_TEXT_TINY: Model = Model {
    id: "speech-to-text-tiny-1",
    task: "Speech into timestamped text, quickly and less accurately, for subtitles",
    tier: 1,
    licence: "Apache-2.0",
    attribution: "OpenAI. Changed by Helicon: converted to Burn at 16 bits",
    files: &[
        File {
            name: "speech-to-text-tiny-1.bpk",
            what: "Its weights",
            sha256: "0ffe9c59aa32c8dcd738c9054cf57b2ec3862ebb6bf48b2a56a4d9fcc386f42e",
            bytes: 75_535_616,
        },
        File {
            name: "speech-to-text-tiny-1-tokenizer.json",
            what: "Its tokenizer",
            sha256: "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566",
            bytes: 2_480_466,
        },
        File {
            name: "speech-to-text-tiny-1-licence.txt",
            what: "The Apache License 2.0, its weights' licence",
            sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
            bytes: 11_358,
        },
    ],
};

/// Voice activity: Silero VAD v5, so speech to text reads only where people speak.
pub const VOICE_ACTIVITY: Model = Model {
    id: "voice-activity-1",
    task: "How likely each 32 ms of a recording is to be speech",
    tier: 1,
    licence: "MIT",
    attribution: "Copyright (c) 2020-present Silero Team. Changed by Helicon: converted to Burn",
    files: &[
        File {
            name: "voice-activity-1.bpk",
            what: "Its weights",
            sha256: "a5cfad03af023bc5e79e33402d647257d3532c8d5ccc192175f40fd032948304",
            bytes: 1_239_556,
        },
        File {
            name: "voice-activity-1-licence.txt",
            what: "The MIT licence, its weights' licence",
            sha256: "2e63e9a38b6e8fc0c7bc37ce174caca1862870856c6daf5697cfb785e925520b",
            bytes: 1075,
        },
    ],
};

/// The sound encoder: the audio half of LAION CLAP, so music can be found by how it sounds.
pub const SOUND_ENCODER: Model = Model {
    id: "sound-encoder-1",
    task: "Ten seconds of sound into a vector of what it sounds like, for finding music by its sound",
    tier: 1,
    licence: "Apache-2.0",
    attribution: "LAION CLAP larger_clap_music_and_speech (Wu, Chen and others, 2023). Changed by Helicon: converted to Burn",
    files: &[
        File {
            name: "sound-encoder-1.bpk",
            what: "Its weights",
            sha256: "3c5eb25da2741a5d1f4e5e7c9df8684acf1645c2fcc1e44140fd4d3b0e47e5fa",
            bytes: 274_479_616,
        },
        File {
            name: "sound-encoder-1-licence.txt",
            what: "The Apache License 2.0, its weights' licence",
            sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
            bytes: 11_358,
        },
    ],
};

/// The description encoder: the text half of the same CLAP, putting a description of music
/// beside the sound encoder's vectors.
pub const DESCRIPTION_ENCODER: Model = Model {
    id: "description-encoder-1",
    task: "A description of music into a vector beside the sound encoder's, for finding music by its sound",
    tier: 1,
    licence: "Apache-2.0",
    attribution: "LAION CLAP larger_clap_music_and_speech (Wu, Chen and others, 2023). Changed by Helicon: converted to Burn",
    files: &[
        File {
            name: "description-encoder-1.bpk",
            what: "Its weights",
            sha256: "f72c0d1027a9079c09ce4d21c5c63db457f28af8ad9392915563b99b02580ed3",
            bytes: 501_224_448,
        },
        File {
            name: "description-encoder-1-tokenizer.json",
            what: "Its tokenizer",
            sha256: "dc239041d98de27ffc3975473a1a23e3db4c937b23c138c38bbc66588bd247e5",
            bytes: 2_108_774,
        },
        File {
            name: "description-encoder-1-licence.txt",
            what: "The Apache License 2.0, its weights' licence",
            sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
            bytes: 11_358,
        },
    ],
};

/// Every model this version runs, in the order the Local AI page lists them.
pub const MODELS: [Model; 7] = [
    TEXT_ENCODER,
    MIX_RULES,
    SPEECH_TO_TEXT,
    SPEECH_TO_TEXT_TINY,
    VOICE_ACTIVITY,
    SOUND_ENCODER,
    DESCRIPTION_ENCODER,
];
