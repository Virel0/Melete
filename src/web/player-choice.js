// What this browser plays, and so how the player plays a file: as it is, with only the container
// and audio converted, or converted whole. And how audio and subtitle tracks are named.

import { languageName } from "/web/lib.js";
import { conversionCodec, findDecoders } from "/web/conversion-codec.js";

// ---------- What this browser plays ----------

export const probe = document.createElement("video");
export const mse = window.ManagedMediaSource ?? window.MediaSource;
// Vendored, unchanged, from the hls.js 1.7.3 npm release. Loaded only when a
// conversion plays in a browser without HLS of its own.
export const HLS_MODULE = "/web/hls-1.7.3.mjs";

function videoCodec(v) {
  const tenBit = /10/.test(v.pixel_format ?? "");
  switch (v.codec) {
    case "h264":
      // Browsers decode 8-bit H.264 only.
      return tenBit ? null : "avc1.640033";
    case "hevc":
      return tenBit ? "hvc1.2.4.L153.B0" : "hvc1.1.6.L153.B0";
    case "av1":
      return tenBit ? "av01.0.08M.10" : "av01.0.08M.08";
    case "vp9":
      return tenBit ? "vp09.02.41.10" : "vp09.00.41.08";
    default:
      return null;
  }
}

const AUDIO_CODECS = {
  aac: "mp4a.40.2",
  mp3: "mp4a.6B",
  opus: "opus",
  flac: "flac",
  vorbis: "vorbis",
  ac3: "ac-3",
  eac3: "ec-3",
  alac: "alac",
};

function container(info) {
  const format = info.media?.container ?? "";
  if (format.includes("mp4")) return "video/mp4";
  // ffprobe calls Matroska and WebM alike; browsers play only the WebM kind.
  if (format.includes("webm") && info.path.toLowerCase().endsWith(".webm")) return "video/webm";
  return null;
}

// Dolby Vision without a fallback (profile 5) shows wrong colours anywhere but a Dolby Vision
// player, so it's always converted.
function wrongColours(v) {
  return v.dolby_vision && v.dolby_vision.fallback === null;
}

// Room left for the sound beside a conversion's video, as the server leaves it under a way in's
// limit: AAC's most, for surround sound.
const AUDIO_ALLOWANCE = 384_000;

// Whether the file takes more than `limit` bits a second: the way in to the server's limit (its
// `max_bitrate`, which the server holds a conversion to) or the viewer's quality limit. Over
// either, it plays only converted. One whose rate can't be told counts as over.
function overLimit(info, limit) {
  if (!limit) return false;
  const media = info.media;
  const bits = media?.bit_rate ?? (media?.duration_seconds ? (info.size * 8) / media.duration_seconds : null);
  return bits == null || bits > limit;
}

// The video bits a second a conversion is held to under the viewer's quality limit `quality`,
// leaving room for the sound; null when there's no limit or the file is within it.
function heldTo(info, quality) {
  return overLimit(info, quality) ? Math.max(quality - AUDIO_ALLOWANCE, 100_000) : null;
}

// What this browser decodes of the HEVC and AV1 a conversion of the file could be, and whether
// the display shows HDR (conversion-codec.js); null when no conversion of it gains from them.
// Asked once per file; `choice.decoders` carries the answer to choose().
export async function conversionDecoders(info) {
  try {
    return await findDecoders(info.media?.video[0], {
      mediaCapabilities: navigator.mediaCapabilities,
      // A browser without Media Source plays conversions through its own HLS.
      isTypeSupported: (type) => (mse ? mse.isTypeSupported(type) : probe.canPlayType(type) !== ""),
      type: mse ? "media-source" : "file",
      hdrDisplay: matchMedia("(dynamic-range: high)").matches,
    });
  } catch {
    return null;
  }
}

// How to play the file with these choices: { direct: true } or a transcode request. Whether it
// plays as it is or copied is decided as ever; only a conversion's codec can be HEVC or AV1.
export function choose(info, choice) {
  return chooseWithWhy(info, choice).mode;
}

// choose(), with why a conversion has the codec it has (for the playback report); why is null
// when it isn't a conversion.
export function chooseWithWhy(info, choice) {
  const mode = playWay(info, choice);
  if (mode.video_codec !== "h264") return { mode, why: null };
  // A conversion asked for because the browser refused the file stays H.264, which plays
  // everywhere.
  if (choice.transportFailed) return { mode, why: "the transport copy was unavailable" };
  if (choice.fallback || !info.media) return { mode, why: "the browser refused the file as it is" };
  const { codec, why } = conversionCodec(info.media.video[0], { ...choice, wayIn: info.max_bitrate }, choice.decoders);
  return { mode: codec === "h264" ? mode : { ...mode, video_codec: codec }, why };
}

// Whether a conversion playing is HEVC or AV1, which falls back to H.264 when it fails to play.
export const canFallBack = (mode, choice) => (mode?.video_codec === "hevc" || mode?.video_codec === "av1") && !choice.onlyH264;

// The player's HEVC or AV1 conversion `s.mode` failed to play (the browser can't decode it after
// all, or its Media Source refuses it): noted, and `reload` asks for it again in H.264, for the
// rest of the session. False, and nothing done, when the conversion isn't one that falls back.
export function fellBack(s, error, reload) {
  if (!canFallBack(s.mode, s.choice)) return false;
  s.log.note("codec_fallback", { from: s.mode.video_codec, error: error ?? null });
  s.choice.onlyH264 = true;
  reload();
  return true;
}

// Whether hls.js reports (in `data`) that the server refused part of a copy.
const copyRefused = (data) =>
  ["fragLoadError", "manifestLoadError"].includes(data.details) && [422, 502].includes(data.response?.code);

// A provisional transport schedule can pass its opening check and later
// refuse a burst. Request a new rendition from the authorized endpoint.
// Never splice a converted fragment into the copy's playlist.
export function transportFallback(s) {
  if (s.mode?.video_codec !== "copy" || s.info.media?.container !== "mpegts" || s.choice.transportFailed) return false;
  s.choice.transportFailed = true;
  s.log.note("codec_fallback", { from: "copy", error: "transport copy unavailable" });
  return true;
}

// A native session gives up after three consecutive failed parts. hls.js
// may still call them nonfatal while it retries for longer than the buffer.
// Keep just the current part number, never its signed URL or the response.
export function refusedPart(s, data) {
  if (!copyRefused(data)) {
    if (data.response || data.type === "networkError" || data.fatal) s.refused = null;
    return false;
  }
  const sn = data.frag?.sn;
  const part = data.details === "fragLoadError" && Number.isSafeInteger(sn) && sn >= 0 ? sn : null;
  const repeated = part !== null && s.refused?.load === s.loads && s.refused.part === part;
  s.refused = { load: s.loads, part, count: repeated ? s.refused.count + 1 : 1 };
  return (data.fatal || s.refused.count >= 3) && transportFallback(s);
}

// A stuck seek can reach its own deadline before the third refusal.
export const stuckOnCopy = (s) => s.refused?.load === s.loads && transportFallback(s);

// Direct, copied or converted (as H.264), as the choices call for.
function playWay(info, choice) {
  const media = info.media;
  // ffprobe couldn't read it; the browser may still manage, and a conversion is the fallback.
  if (!media) return choice.fallback ? { video_codec: "h264" } : { direct: true };
  const v = media.video[0];
  const defaultAudio = media.audio.find((a) => a.default) ?? media.audio[0];
  const audio = media.audio.find((a) => a.index === choice.audio) ?? defaultAudio;
  const held = heldTo(info, choice.quality);
  const request = (codec) => ({
    video_codec: codec,
    ...(audio ? { audio_stream: audio.index } : {}),
    ...(choice.burn ? { burn_subtitle: choice.burn } : {}),
    // An ASS/SSA track this browser can't draw: the server draws it in when it's styled.
    ...(choice.serverDraws ? { subtitle: choice.serverDraws, renders_ass: false } : {}),
    ...(choice.sound ? { audio_mode: choice.sound } : {}),
    ...(held && codec !== "copy" ? { max_bitrate: held } : {}),
  });
  if (choice.burn || choice.serverDraws || choice.fallback || choice.transportFailed || !v || wrongColours(v) || v.interlaced || overLimit(info, info.max_bitrate) || held) return request("h264");
  const vc = videoCodec(v);
  const ac = audio ? AUDIO_CODECS[audio.codec] : null;
  const type = container(info);
  const codecs = [vc, audio ? ac : null].filter(Boolean).join(",");
  // A sound other than as mixed is made by the server, so the file can't play as it is.
  if (type && vc && (!audio || ac) && audio === defaultAudio && !choice.sound && probe.canPlayType(`${type}; codecs="${codecs}"`)) {
    return { direct: true };
  }
  // Only the container or the audio is the problem: keep the video as it is, unless it's HEVC
  // whose parameter sets are only in the stream, which the server won't copy.
  const mp4 = `video/mp4; codecs="${vc}"`;
  const copyPlays = mse?.isTypeSupported(mp4) || probe.canPlayType("application/vnd.apple.mpegurl") && probe.canPlayType(mp4);
  const copyable = (v.codec === "h264" || v.codec === "hevc") && !v.parameter_sets_in_stream_only;
  if (copyable && vc && copyPlays) return request("copy");
  return request("h264");
}

export function describe(mode) {
  if (mode.direct) return "Playing the original file.";
  const sound = SOUNDS.find((s) => s.mode === mode.audio_mode && s.mode);
  // The viewer's quality limit, as they chose it (the request leaves room for the sound).
  const within = mode.max_bitrate ? `${Math.round((mode.max_bitrate + AUDIO_ALLOWANCE) / 1e6)} Mbps` : null;
  const said = `${within ? ` Within ${within}.` : ""}${sound ? ` Sound: ${sound.label.toLowerCase()}.` : ""}`;
  if (mode.burn_subtitle) return `Converting for this browser, with the subtitles drawn in.${said}`;
  if (mode.renders_ass === false) return `Converting for this browser, so styled subtitles can be drawn in.${said}`;
  if (within) return `Converting to stay within ${within}.${sound ? ` Sound: ${sound.label.toLowerCase()}.` : ""}`;
  if (mode.video_codec === "copy") return `Playing the original video; the server converts the container and audio.${said}`;
  if (mode.video_codec === "hevc" || mode.video_codec === "av1") return `Converting to ${mode.video_codec === "av1" ? "AV1" : "HEVC"} for this browser.${said}`;
  return `Converting for this browser.${said}`;
}

// The sounds a conversion can have, as the server names them ("" for as mixed).
export const SOUNDS = [
  { mode: "", label: "As mixed" },
  { mode: "dialogue", label: "Clear dialogue" },
  { mode: "levelled", label: "Even volume" },
];

// ---------- Labels ----------

export function audioLabel(a) {
  const parts = [languageName(a.language), a.title, a.channel_layout ?? (a.channels ? `${a.channels} channels` : null), a.codec.toUpperCase()];
  return parts.filter(Boolean).join(", ");
}

export function subtitleLabel(t) {
  const parts = [languageName(t.language) ?? "Unknown language", t.title];
  if (t.forced) parts.push("forced");
  if (t.hearing_impaired) parts.push("SDH");
  if (!t.text) parts.push("drawn into the picture");
  return parts.filter(Boolean).join(", ");
}
