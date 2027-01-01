# syntax=docker/dockerfile:1
FROM rust:1.99-slim-trixie@sha256:1a939748a7cbab172de91a014e3804a97af1394a8c844faa67fce9401c4e40fb AS build
WORKDIR /src
# Cargo features to build with besides pieria (docs/PIERIA.md): none for Melete's own image; the
# release's `-ai` image is built with local-ai, Melete's own models' code (docs/LOCAL-AI.md). The
# models aren't in either.
ARG MELETE_FEATURES=

# Build dependencies first so source edits don't invalidate this layer.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked --features pieria ${MELETE_FEATURES:+--features "$MELETE_FEATURES"} \
    && rm -rf src

# Migrations are compiled into the binary.
COPY migrations ./migrations
COPY src ./src
# The filler data is compiled in too, and the example Gluetun roles file new VPN keys go into.
COPY data ./data
COPY gluetun-roles.example.toml ./
RUN touch src/main.rs && cargo build --release --locked --features pieria ${MELETE_FEATURES:+--features "$MELETE_FEATURES"}

# The Pieria release Cargo.toml's pieria-probe is from, with its licences. Nothing runs it until a
# setting turns something on. Its program is for x86-64 only, so an image for another processor
# goes without.
FROM debian:trixie-slim@sha256:62bd423aeee912639ca8ee681c2b762cb3e25137e0a92b20be455898a9f034ad AS pieria
ARG TARGETARCH
ADD --checksum=sha256:d0764a0073d0c783e58fb92c8c8e6f29706bc395e9353571c9fcb256e5b27c89 \
    https://github.com/Virel0/Pieria/releases/download/v0.1.0/pieria-v0.1.0-linux-x86_64.tar.gz /pieria.tar.gz
RUN mkdir -p /out/bin /out/share/doc/pieria \
    && tar -xzf /pieria.tar.gz -C /out/share/doc/pieria --no-same-owner \
    && if [ "${TARGETARCH:-amd64}" = amd64 ]; then mv /out/share/doc/pieria/pieria /out/bin/; \
       else rm /out/share/doc/pieria/pieria; fi

FROM debian:trixie-slim@sha256:62bd423aeee912639ca8ee681c2b762cb3e25137e0a92b20be455898a9f034ad
# CA certificates for HTTPS to TMDB, a font for burned-in subtitles, bsdtar for CBR and CB7
# comics, and jellyfin-ffmpeg (ffmpeg with NVENC/NVDEC and CUDA
# tone mapping) from Jellyfin's repository. The build stops unless the key file holds exactly
# one key, the Jellyfin Team's.
ARG JELLYFIN_KEY_FINGERPRINT=4918AABC486CA052358D778D49023CD01DE21A7B
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl gnupg \
    && curl -fsSL https://repo.jellyfin.org/jellyfin_team.gpg.key -o /tmp/jellyfin.asc \
    && gpg --show-keys --with-colons /tmp/jellyfin.asc \
        | awk -F: '/^pub/ { keys++ } /^fpr/ && !fpr { fpr = $10 } END { exit !(keys == 1 && fpr == ENVIRON["JELLYFIN_KEY_FINGERPRINT"]) }' \
    && gpg --dearmor -o /usr/share/keyrings/jellyfin.gpg /tmp/jellyfin.asc \
    && echo "deb [signed-by=/usr/share/keyrings/jellyfin.gpg] https://repo.jellyfin.org/debian trixie main" \
        > /etc/apt/sources.list.d/jellyfin.list \
    && apt-get update \
        && apt-get install -y --no-install-recommends jellyfin-ffmpeg8=8.1.3-1-trixie fonts-dejavu-core libarchive-tools \
    && apt-get purge -y curl gnupg \
    && apt-get autoremove -y \
    && rm -rf /var/lib/apt/lists/* /tmp/jellyfin.asc /root/.gnupg \
    && groupadd --system --gid 10001 melete \
    && useradd --system --uid 10001 --gid melete --no-create-home melete \
    && install -d -o melete -g melete /config /transcode
COPY --from=build /src/target/release/melete /usr/local/bin/melete
COPY --from=pieria /out /usr/local
# Melete's own profile pictures, the gallery's first category.
COPY avatars /usr/share/melete/avatars
# The root filesystem is read-only; fontconfig (for burned-in subtitles) caches here instead.
ENV XDG_CACHE_HOME=/transcode/.cache
USER melete
EXPOSE 8100
# Marks a Melete that stopped answering unhealthy; the server's own watchdog ends it after two
# minutes without an answer, so the restart policy starts it again.
HEALTHCHECK --interval=30s --timeout=15s --start-period=2m --retries=3 \
    CMD ["/usr/local/bin/melete", "healthcheck"]
CMD ["/usr/local/bin/melete"]
