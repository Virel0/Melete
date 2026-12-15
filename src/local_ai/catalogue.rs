//! The models this version of Melete runs, and every file each is made of, as Helicon's
//! `models.toml` lists them at the commit `Cargo.toml` pins. A file is only loaded when it has
//! exactly this size and SHA-256. The translation pairs aren't in `models.toml` yet: they're
//! listed as Helicon's converter makes them (`helicon-convert opus-mt`) from the publisher's
//! files at the revisions named.

use serde::Serialize;

/// The Helicon release this version of Melete downloads its models' files from, when an admin
/// asks ([`super::download`]): one release per version of Melete, never one an admin names.
pub const HELICON_VERSION: &str = "0.1.0";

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

/// The Apache License 2.0's text, as Helicon publishes it beside a model.
const APACHE_SHA256: &str = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30";

/// An OPUS-MT pair (Marian, Apache-2.0) as Helicon converts it, from the publisher's files at
/// `revision`: its weights, then its source language's SentencePiece model and its vocabulary
/// as published, then its licence, each with its SHA-256 and size.
macro_rules! translator {
    ($pair:literal, $from:literal, $into:literal, $revision:literal,
     $weights:literal, $weights_bytes:literal, $spm:literal, $spm_bytes:literal,
     $vocab:literal, $vocab_bytes:literal) => {
        Model {
            id: concat!("translation-", $pair, "-1"),
            task: concat!(
                "Subtitles from ",
                $from,
                " into ",
                $into,
                ", when someone asks"
            ),
            tier: 1,
            licence: "Apache-2.0",
            attribution: concat!(
                "Language Technology Research Group, University of Helsinki (opus-mt-",
                $pair,
                ", revision ",
                $revision,
                "). Changed by Helicon: converted to Burn"
            ),
            files: &[
                File {
                    name: concat!("translation-", $pair, "-1.bpk"),
                    what: "Its weights",
                    sha256: $weights,
                    bytes: $weights_bytes,
                },
                File {
                    name: concat!("translation-", $pair, "-1-source.spm"),
                    what: concat!("Its ", $from, " SentencePiece model, as published"),
                    sha256: $spm,
                    bytes: $spm_bytes,
                },
                File {
                    name: concat!("translation-", $pair, "-1-vocab.json"),
                    what: "Its vocabulary, as published",
                    sha256: $vocab,
                    bytes: $vocab_bytes,
                },
                File {
                    name: concat!("translation-", $pair, "-1-licence.txt"),
                    what: "The Apache License 2.0, its weights' licence",
                    sha256: APACHE_SHA256,
                    bytes: 11_358,
                },
            ],
        }
    };
}

/// The translation models, one for each pair of languages, from and into: those Helicon has
/// checked against the publisher's code.
pub const TRANSLATORS: [Model; 10] = [
    translator! {
        "fr-en", "French", "English", "c4aed37b318c",
        "f024c7f52c4a6b32dea1cfbd143dfe06dd4fa3b2c423b74135e1ac954e1fd671", 298_698_752,
        "78d0e717c77053f1c4b856d8661d9cb87c64f083a35418c087b9146300e4f585", 802_397,
        "945c604346ce15ce4aff9001001e7f925e336d942c4087017f191871162cbdc4", 1_339_166
    },
    translator! {
        "ja-en", "Japanese", "English", "0770961a39ba",
        "408df33e77c13a85158595aeb234f3eafde930060d86942106a8a176e4ef7c62", 301_165_312,
        "d0b5c3b10b5959f056ff2c86e2f2356129242ff1fc72d3a4a34d6a8c0eee4e57", 781_853,
        "0483c9c2b3deade6d6fbfe149eccf9cd3c44c77b348232030ae2d81400d65b61", 1_501_341
    },
    translator! {
        "de-en", "German", "English", "1a922f3b32a8",
        "fed12cb6c9e6d5372b9c04a7bedae5810a43de28fc0fbdf0644d25f6e443edb3", 295_799_296,
        "bbd1f495eea99c8e21ae086d9146e0fa7b096c3dfdd9ba07ab8b631889df5c9b", 796_845,
        "0d70d89fee4a8b4ef99a56d712163baadcabd5600a597f71515547ee70306329", 1_273_232
    },
    translator! {
        "es-en", "Spanish", "English", "c96e2c5399eb",
        "77120e9d2c902c12fa94ce58e62e29f858777e4298318d2175bdf746446693b8", 309_958_144,
        "e236ee6d866b635c0142114f8647f39831f9d92534aa2aad75c942f6a78ad0e3", 825_924,
        "257f346d7a6b2ecceafcca8ba05648ce2fd68dfaf105fb0e913dca7198f3f6d5", 1_590_040
    },
    translator! {
        "it-en", "Italian", "English", "42556a0848fc",
        "0083914e0f0991fcb03f09c41176e667636fdb23632dd6e9d4006072b4c60880", 341_513_728,
        "1bd307e2756991d470e4b40172147f7889b46a323b1a9a2150e66274825b1f21", 813_709,
        "f4ea61764cde265f25c2824bfe5b945685526ede81c5f2f76715a5652a63ccdb", 2_369_833
    },
    translator! {
        "en-fr", "English", "French", "dd7f6540a7a4",
        "d5275c920c67f800dbae3a73ba2af966e29d30e32513bb52dc305c115beab053", 298_698_752,
        "173e9f493a668fe396d599e28d414a201193094e6ffd7a4678e5aab0f6d3d838", 778_395,
        "945c604346ce15ce4aff9001001e7f925e336d942c4087017f191871162cbdc4", 1_339_166
    },
    translator! {
        "ja-fr", "Japanese", "French", "a14bc251dd3c",
        "304a7c82910f441b4d26aa0d02803e9dca8e25d0c633a35cd79ee08fbcd07622", 303_576_576,
        "b568020ecc40d8af58d32d009fcf0006e24d8e7328103c2a0ab30bd004b16238", 788_443,
        "c645ba23e4c0d268ad9147f9c161761076a45d232cf5f227dc6c040321f47fbd", 1_592_563
    },
    translator! {
        "de-fr", "German", "French", "2b4fe242d21e",
        "4cda9b57616e44b4a43c0cf9d14542d2d8bd16670c65dc2533340dc11693173b", 302_062_080,
        "965802053f4a59f81d48283bd1160ed49950124891f8f532d98945de4f5e58eb", 827_737,
        "f0b50c6f6c01e5d7ad62872e61aefe1ddeb52c7740c80f0caa16cc6c0bdd129b", 1_464_136
    },
    translator! {
        "es-fr", "Spanish", "French", "f8be65b3aff0",
        "768a8d130d37b54f424c7a7330c9f2a81ac44152215d986d200692166d5ef836", 330_110_976,
        "0807c7b3dabe387a083700920a4b406c7656db09922bf934c25c2fab24706c4d", 818_689,
        "c9030ac4070b1477fd6e697ba9d867add990214942e93dcd6af679044dc1e269", 2_337_705
    },
    translator! {
        "it-fr", "Italian", "French", "f28e1c68d391",
        "e3111cebd1c06359a7075d111522084afbbf8dda9e005556eb3407c30293e3b7", 298_364_416,
        "7bdce190b91dcd93a386b7f584dbed229fa78a89d16ed0742ad1f348d9082005", 813_967,
        "25098142de80d839f09f4933a9623f0ca53ee2f4e2967c2578cb2cbbef97625d", 1_417_263
    },
];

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
pub const MODELS: [Model; 17] = [
    TEXT_ENCODER,
    MIX_RULES,
    SPEECH_TO_TEXT,
    SPEECH_TO_TEXT_TINY,
    VOICE_ACTIVITY,
    SOUND_ENCODER,
    DESCRIPTION_ENCODER,
    TRANSLATORS[0],
    TRANSLATORS[1],
    TRANSLATORS[2],
    TRANSLATORS[3],
    TRANSLATORS[4],
    TRANSLATORS[5],
    TRANSLATORS[6],
    TRANSLATORS[7],
    TRANSLATORS[8],
    TRANSLATORS[9],
];
