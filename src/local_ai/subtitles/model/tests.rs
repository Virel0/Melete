use burn::tensor::Device;
use helicon_models::{VoiceActivity, WhisperConfig};

use super::super::super::files::State;
use super::super::super::testing::model_of;
use super::super::making::listen;
use super::*;

/// A Whisper of tiny's vocabulary and languages, with random weights a few numbers wide.
fn little() -> WhisperConfig {
    WhisperConfig {
        width: 8,
        heads: 2,
        encoder_layers: 1,
        decoder_layers: 1,
        feed_forward: 16,
        ..WhisperConfig::tiny()
    }
}

/// A tokenizer with a few of Whisper's pieces.
const TOKENIZER: &[u8] =
    r#"{"model": {"vocab": {"Hello": 15947, "Ġworld": 1002, "!": 0}}}"#.as_bytes();

/// A models folder with a little Whisper and voice activity, with random weights, and their
/// catalogue entries: speech to text's weights, tokenizer and licence, and voice activity's
/// weights.
fn folder() -> (tempfile::TempDir, Model, Model) {
    let dir = tempfile::tempdir().unwrap();
    let device = Device::flex();
    let speech = dir.path().join("speech.bpk");
    little().init(&device).save(&speech).unwrap();
    let voice = dir.path().join("voice.bpk");
    VoiceActivity::init(&device).save(&voice).unwrap();
    std::fs::write(dir.path().join("speech-tokenizer.json"), TOKENIZER).unwrap();
    std::fs::write(dir.path().join("speech-licence.txt"), b"MIT").unwrap();
    let speech_model = model_of(&[
        ("speech.bpk", &std::fs::read(&speech).unwrap()),
        ("speech-tokenizer.json", TOKENIZER),
        ("speech-licence.txt", b"MIT"),
    ]);
    let voice_model = model_of(&[("voice.bpk", &std::fs::read(&voice).unwrap())]);
    (dir, speech_model, voice_model)
}

#[test]
fn the_models_are_made_from_checked_files_and_read_a_recording() {
    let (dir, speech, voice) = folder();
    let model = SpeechModel::load(dir.path(), &speech, &little(), &voice, 2).unwrap();
    assert_eq!(model.languages().len(), 99);
    assert_eq!(model.languages()[0], "en");

    // Two seconds of noise: one probability for every 32 ms, each one a probability.
    let noise: Vec<f32> = (0..32_000)
        .map(|i| ((i * 7919 % 1000) as f32 / 500.0) - 1.0)
        .collect();
    let probabilities = model.speech(&noise).unwrap();
    assert_eq!(probabilities.len(), 63);
    assert!(probabilities.iter().all(|p| (0.0..=1.0).contains(p)));
    assert!(model.language(&noise).unwrap() < 99);

    // Whatever random weights say, each line is within the speech it was read from.
    let speech = 8000..24_000;
    let joined = Joined::of(&noise, std::slice::from_ref(&speech));
    for cue in model.cues(&joined, 0).unwrap() {
        assert!(cue.start >= 0.5 && cue.end <= 1.5 + 0.5, "{cue:?}");
        assert!(!cue.text.trim().is_empty());
    }
    listen(&model, &noise, true, None).unwrap();
}

#[test]
fn a_file_that_isnt_the_catalogues_stops_the_models_being_made() {
    let (dir, speech, voice) = folder();
    std::fs::remove_file(dir.path().join("speech-licence.txt")).unwrap();
    assert!(matches!(
        SpeechModel::load(dir.path(), &speech, &little(), &voice, 1),
        Err(LoadError::File("speech-licence.txt", State::Missing))
    ));
    std::fs::write(dir.path().join("voice.bpk"), b"other weights").unwrap();
    assert!(matches!(
        SpeechModel::load(dir.path(), &speech, &little(), &voice, 1),
        Err(LoadError::File("voice.bpk", State::WrongSize))
    ));
}

#[test]
fn the_small_model_is_whisper_tiny_and_the_large_one_turbo() {
    assert_eq!(
        SpeechModel::config(&super::super::super::catalogue::SPEECH_TO_TEXT_TINY),
        WhisperConfig::tiny()
    );
    assert_eq!(
        SpeechModel::config(&super::super::super::catalogue::SPEECH_TO_TEXT),
        WhisperConfig::large_v3_turbo()
    );
}
