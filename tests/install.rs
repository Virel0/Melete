//! What an install runs: `compose.yaml` pulls the published release of this version unless
//! `.env` names another image, and building from source is an override of its own, so neither
//! choice means editing a tracked file. The same goes for the user Melete runs as, the GPU and
//! the libraries.

use std::path::Path;

fn read(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The service's lines in a compose file that start with `key:`, trimmed.
fn lines_with<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&format!("{key}:")))
        .collect()
}

#[test]
fn compose_runs_this_versions_release_unless_env_names_another() {
    let compose = read("compose.yaml");
    let wanted = format!(
        "image: ${{MELETE_IMAGE:-ghcr.io/virel0/melete:{}}}",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        lines_with(&compose, "image"),
        [wanted.as_str()],
        "compose.yaml should run the release Cargo.toml names"
    );
    assert!(
        lines_with(&compose, "build").is_empty(),
        "building belongs in compose.build.yaml"
    );
}

#[test]
fn the_separator_runs_this_versions_release_unless_env_names_another() {
    let compose = read("compose.stems.yaml");
    let wanted = format!(
        "image: ${{MELETE_STEMS_IMAGE:-ghcr.io/virel0/melete:{}-stems}}",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(lines_with(&compose, "image"), [wanted.as_str()]);
    assert!(
        lines_with(&compose, "build").is_empty(),
        "compose.stems.yaml builds nothing"
    );
}

#[test]
fn the_trailer_downloader_runs_this_versions_release_as_meletes_user_behind_the_vpn() {
    let compose = read("compose.trailers.yaml");
    let wanted = format!(
        "image: ${{MELETE_TRAILERS_IMAGE:-ghcr.io/virel0/melete:{}-trailers}}",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(lines_with(&compose, "image"), [wanted.as_str()]);
    assert!(lines_with(&compose, "build").is_empty());
    assert_eq!(
        lines_with(&compose, "user"),
        [r#"user: "${MELETE_USER:-10001:10001}""#]
    );
    assert_eq!(
        lines_with(&compose, "network_mode"),
        [r#"network_mode: "service:gluetun""#],
        "only ever through the VPN"
    );
    assert!(lines_with(&compose, "ports").is_empty(), "no port");
}

#[test]
fn the_local_ai_image_runs_this_versions_release_in_meletes_place_unless_env_names_another() {
    let compose = read("compose.ai.yaml");
    let wanted = format!(
        "image: ${{MELETE_AI_IMAGE:-ghcr.io/virel0/melete:{}-ai}}",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(lines_with(&compose, "image"), [wanted.as_str()]);
    assert!(
        lines_with(&compose, "build").is_empty(),
        "compose.ai.yaml builds nothing"
    );
    // Only Melete's image changes: no container, folder or setting of its own.
    let set: Vec<&str> = compose
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert_eq!(set, ["services:", "melete:", wanted.as_str()]);
}

#[test]
fn meletes_own_image_is_built_with_no_features_and_the_ai_image_with_the_local_ai() {
    let dockerfile = read("Dockerfile");
    assert!(
        dockerfile.lines().any(|l| l == "ARG MELETE_FEATURES="),
        "none unless the build asks"
    );
    let builds: Vec<&str> = dockerfile
        .lines()
        .filter(|l| l.contains("cargo build"))
        .collect();
    assert_eq!(builds.len(), 2, "the dependencies, then Melete");
    for build in builds {
        assert!(
            build.contains(r#"${MELETE_FEATURES:+--features "$MELETE_FEATURES"}"#),
            "{build}"
        );
    }
    let workflow = read(".github/workflows/release.yml");
    assert!(workflow.contains("features: local-ai"));
    assert!(workflow.contains(r#"features=(--build-arg "MELETE_FEATURES=$FEATURES")"#));
}

#[test]
fn building_from_source_is_an_override() {
    let build = read("compose.build.yaml");
    assert_eq!(lines_with(&build, "build"), ["build: ."]);
    assert_eq!(lines_with(&build, "image"), ["image: melete:dev"]);
}

/// What `user:` says in every container that reads or writes Melete's files.
const MELETES_USER: &str = r#"user: "${MELETE_USER:-10001:10001}""#;

#[test]
fn every_container_sharing_meletes_files_runs_as_meletes_user() {
    for file in [
        "compose.yaml",
        "compose.stems.yaml",
        "compose.soulseek.yaml",
    ] {
        assert_eq!(
            lines_with(&read(file), "user"),
            [MELETES_USER],
            "{file}: one container, as MELETE_USER says"
        );
    }
}

#[test]
fn the_default_user_is_the_images_own() {
    let dockerfile = read("Dockerfile");
    let has = |text: &str| dockerfile.lines().any(|l| l.contains(text));
    assert!(has("groupadd --system --gid 10001 melete"), "its group");
    assert!(has("useradd --system --uid 10001 --gid melete"), "its user");
    assert!(has("USER melete"));
}

#[test]
fn transcoding_is_on_the_cpu_unless_the_gpu_file_is_added() {
    let compose = read("compose.yaml");
    assert_eq!(
        lines_with(&compose, "MELETE_HWACCEL"),
        ["MELETE_HWACCEL: ${MELETE_HWACCEL:-none}"],
        "the CPU unless .env says otherwise"
    );
    assert!(
        lines_with(&compose, "deploy").is_empty() && !compose.contains("driver: nvidia"),
        "no GPU reserved: compose starts on a host without the NVIDIA Container Toolkit"
    );
    let nvidia = read("compose.nvidia.yaml");
    assert_eq!(
        lines_with(&nvidia, "MELETE_HWACCEL"),
        ["MELETE_HWACCEL: ${MELETE_HWACCEL:-nvenc}"]
    );
    assert_eq!(lines_with(&nvidia, "deploy"), ["deploy:"]);
    assert_eq!(lines_with(&nvidia, "- driver"), ["- driver: nvidia"]);
    assert!(
        lines_with(&nvidia, "image").is_empty() && lines_with(&nvidia, "build").is_empty(),
        "it only gives Melete the GPU"
    );
}

#[test]
fn a_hosts_own_compose_file_is_never_tracked() {
    let ignored = read(".gitignore");
    assert!(
        ignored.lines().any(|l| l.trim() == "/compose.local.yaml"),
        "library changes go in compose.local.yaml, which updates never touch"
    );
}

#[test]
fn the_address_for_watch_party_guests_reaches_the_container() {
    assert_eq!(
        lines_with(&read("compose.yaml"), "MELETE_PARTY_URL"),
        ["MELETE_PARTY_URL: ${MELETE_PARTY_URL:-}"],
        "set in .env, it has to be passed on to do anything"
    );
}
