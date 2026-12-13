use burn::tensor::Device;
use helicon_models::SoundEncoder;

use super::super::super::files::State;
use super::super::super::testing::model_of;
use super::*;

/// The length of `vector`.
fn length(vector: &[f32]) -> f32 {
    vector.iter().map(|x| x * x).sum::<f32>().sqrt()
}

#[test]
fn the_sound_encoder_is_made_from_checked_files_and_reads_sound() {
    let dir = tempfile::tempdir().unwrap();
    let weights = dir.path().join("test-model-1.bpk");
    SoundEncoder::init(&Device::flex()).save(&weights).unwrap();
    let model = model_of(&[("test-model-1.bpk", &std::fs::read(&weights).unwrap())]);
    let encoder = SoundModel::load(dir.path(), &model, 2).unwrap();
    // A second of noise: a vector of 512 numbers, of unit length.
    let noise: Vec<f32> = (0..48_000)
        .map(|i| ((i * 7919 % 1000) as f32 / 500.0) - 1.0)
        .collect();
    let vector = encoder.embed(&noise).unwrap();
    assert_eq!(vector.len(), 512);
    assert!((length(&vector) - 1.0).abs() < 1e-4);
    // More than ten seconds at once is the caller's mistake, not a vector.
    assert!(encoder.embed(&vec![0.1; 480_001]).is_err());

    // A file cut short isn't loaded.
    std::fs::write(&weights, b"cut short").unwrap();
    assert!(matches!(
        SoundModel::load(dir.path(), &model, 1),
        Err(LoadError::File("test-model-1.bpk", State::WrongSize))
    ));
}

#[test]
fn files_that_are_the_catalogues_but_no_model_arent_loaded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test-model-1.bpk"), b"not weights").unwrap();
    let model = model_of(&[("test-model-1.bpk", b"not weights")]);
    assert!(matches!(
        SoundModel::load(dir.path(), &model, 1),
        Err(LoadError::Model(_))
    ));
    assert!(matches!(
        DescriptionModel::load(dir.path(), &model, 1),
        Err(LoadError::Model(_))
    ));
    std::fs::remove_file(dir.path().join("test-model-1.bpk")).unwrap();
    assert!(matches!(
        SoundModel::load(dir.path(), &model, 1),
        Err(LoadError::File("test-model-1.bpk", State::Missing))
    ));
}
