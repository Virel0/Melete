// Which video codec a conversion asks the server for: H.264 unless HEVC or AV1 gains something
// for this file in this browser, and the browser decodes it in hardware. Pure: the browser's
// answers come in as arguments, so tests/web runs it under Node.
//
// - findDecoders(v, env): asks the browser, once per file, whether it decodes the HEVC and AV1 a
//   conversion of video stream `v` would carry, and whether in hardware (`powerEfficient`):
//   MediaCapabilities.decodingInfo first, else isTypeSupported. Null when no conversion of this
//   file could gain from them, so nothing is asked.
// - conversionCodec(v, choice, decoders): { codec, why }, sync, for each conversion asked for.
//   - HDR10 or HLG kept: only on an HDR display, with a hardware decoder for its 10-bit HDR
//     codec string; otherwise H.264, tone-mapped by the server as before.
//   - A picture above 1440 lines (where H.264 held to a bitrate stops), when the bitrate the
//     conversion is held to, if any, is over the server's top rung, so HEVC and AV1 keep the
//     source's size; otherwise every codec gets the same picture and H.264 has the widest
//     support and the server's speed watchdog.
//   - AV1 before HEVC when both decode in hardware. A codec decoded only in software is never
//     picked: at 4K it drops frames, and below it there's no gain worth the battery.
//   - Once HEVC or AV1 failed to play (`choice.onlyH264`), H.264 for the rest of the session.

// The server's ladder (src/transcode/ladder.rs): held to at most this many video bits a second,
// every codec gets a picture of 1440 lines or fewer; above it, HEVC and AV1 keep the source's.
const TOP_RUNG_BITS = 20_000_000;
// The tallest picture an H.264 conversion held to a bitrate is made at.
const H264_TALLEST = 1440;
// The room the player leaves for the sound under a limit (player-choice.js).
const AUDIO_ALLOWANCE = 384_000;

const NAMES = { av1: "AV1", hevc: "HEVC" };

// What the stream's picture is to the server (src/probe.rs, VideoStream::picture): a Dolby
// Vision file is its fallback's picture, or Dolby Vision only.
function pictureOf(v) {
  if (!v.hdr) return "sdr";
  if (v.hdr === "HDR10") return "hdr10";
  if (v.hdr === "HLG") return "hlg";
  const fallback = v.dolby_vision?.fallback;
  return fallback === "hdr10" || fallback === "hlg" || fallback === "sdr" ? fallback : "dolby_vision";
}

// What an HEVC or AV1 conversion of `v` carries (src/transcode/plan.rs): HDR10 and HLG kept in
// 10 bits; a picture with subtitles drawn in, or Dolby Vision only, tone-mapped to SDR in 8 bits;
// a 10- or 12-bit SDR picture kept in 10 bits.
export function conversionPicture(v, { burn = false } = {}) {
  const picture = pictureOf(v);
  const hdr = burn ? null : picture === "hdr10" ? "pq" : picture === "hlg" ? "hlg" : null;
  const tenBit = /10|12/.test(v.pixel_format ?? "") && !burn && picture !== "dolby_vision";
  const height = v.height ?? 1080;
  return { hdr, tenBit, height, width: v.width ?? Math.round((height * 16) / 9), framerate: v.frame_rate ?? 30 };
}

// The codec strings for that picture, as the server's fMP4 init segment names them: HEVC tagged
// hvc1, Main or Main 10; AV1 Main, 8 or 10 bits. Level 4.1 up to 1080 lines, 5.1 above.
export function codecStrings(pic) {
  const big = pic.height > 1080;
  return {
    av1: `av01.0.${big ? "13" : "08"}M.${pic.tenBit ? "10" : "08"}`,
    hevc: `${pic.tenBit ? "hvc1.2.4" : "hvc1.1.6"}.L${big ? "153" : "123"}.B0`,
  };
}

// The server's bitrate for a picture this many lines high (src/transcode/plan.rs).
function bitrateFor(height) {
  return height >= 2160 ? 25_000_000 : height >= 1440 ? 16_000_000 : height >= 1080 ? 10_000_000 : 5_000_000;
}

// The MediaCapabilities question for `codec` carrying `pic`.
export function decodingQuery(pic, codec, type = "media-source") {
  const video = {
    contentType: `video/mp4; codecs="${codecStrings(pic)[codec]}"`,
    width: pic.width,
    height: pic.height,
    bitrate: bitrateFor(pic.height),
    framerate: pic.framerate,
  };
  if (pic.hdr) Object.assign(video, { transferFunction: pic.hdr, colorGamut: "rec2020" });
  return { type, video };
}

// Whether the browser decodes `codec` carrying `pic`, and in hardware. Without MediaCapabilities
// (or when it refuses the question), isTypeSupported says only whether it decodes it: HEVC then
// counts as hardware, since browsers decode HEVC only through the platform's hardware decoder;
// AV1, which browsers also decode in software, doesn't.
async function decodes(pic, codec, env) {
  const query = decodingQuery(pic, codec, env.type);
  if (env.mediaCapabilities?.decodingInfo) {
    try {
      const { supported, powerEfficient } = await env.mediaCapabilities.decodingInfo(query);
      return { supported: Boolean(supported), powerEfficient: Boolean(supported && powerEfficient), asked: "decodingInfo" };
    } catch {
      // An older browser that doesn't know a field: asked the plain way.
    }
  }
  let supported = false;
  try {
    supported = Boolean(env.isTypeSupported?.(query.video.contentType));
  } catch {
    supported = false;
  }
  return { supported, powerEfficient: supported && codec === "hevc", asked: "isTypeSupported" };
}

async function both(pic, env) {
  const [av1, hevc] = await Promise.all([decodes(pic, "av1", env), decodes(pic, "hevc", env)]);
  return { av1, hevc };
}

// The browser's decoders for the conversions of `v` that could gain from HEVC or AV1: its picture
// as kept (HDR, 10 bits) and with subtitles drawn in (SDR, 8 bits). `env`: { mediaCapabilities,
// isTypeSupported, hdrDisplay, type }.
export async function findDecoders(v, env) {
  if (!v) return null;
  const kept = conversionPicture(v);
  const burned = conversionPicture(v, { burn: true });
  const tall = kept.height > H264_TALLEST;
  if (!kept.hdr && !tall) return null;
  // HDR on an SDR display stays H.264, so its HDR decoders needn't be asked about.
  const keptNeeded = kept.hdr ? Boolean(env.hdrDisplay) : tall;
  const sameAsBurned = kept.hdr === burned.hdr && kept.tenBit === burned.tenBit;
  const keptDecoders = keptNeeded ? await both(kept, env) : null;
  const burnedDecoders = !tall ? null : sameAsBurned && keptDecoders ? keptDecoders : await both(burned, env);
  return { hdrDisplay: Boolean(env.hdrDisplay), kept: keptDecoders, burned: burnedDecoders };
}

// The lowest limit a conversion is held to, in video bits a second: the viewer's quality, the
// way in's, or a party's cap; null for none.
function heldTo(choice) {
  const limits = [choice.quality, choice.wayIn, choice.cap].filter((bits) => bits > 0);
  return limits.length ? Math.min(...limits) - AUDIO_ALLOWANCE : null;
}

const h264 = (why) => ({ codec: "h264", why });

// The codec for a conversion of `v` with these choices, and why, in a few words.
export function conversionCodec(v, choice, decoders) {
  if (!v) return h264("no video stream");
  if (choice.onlyH264) return h264("HEVC or AV1 failed to play here");
  // The server may or may not draw them in, so what the conversion carries isn't known.
  if (choice.serverDraws) return h264("styled subtitles the server may draw in");
  const burn = Boolean(choice.burn);
  const pic = conversionPicture(v, { burn });
  if (!pic.hdr && pic.height <= H264_TALLEST) return h264("no gain over H.264 at this size");
  if (!decoders) return h264("this browser's decoders weren't asked about");
  if (pic.hdr && !decoders.hdrDisplay) return h264("HDR on an SDR display, tone-mapped by the server");
  const held = heldTo(choice);
  if (!pic.hdr && held !== null && held <= TOP_RUNG_BITS) return h264("held to a bitrate where every codec gets the same picture size");
  const found = burn ? decoders.burned : decoders.kept;
  const hardware = ["av1", "hevc"].find((codec) => found?.[codec]?.supported && found[codec].powerEfficient);
  const what = pic.hdr ? `10-bit ${pic.hdr === "pq" ? "HDR10" : "HLG"}` : `${pic.height}p`;
  if (!hardware) return h264(`no hardware decoder for ${what} HEVC or AV1`);
  const gain = pic.hdr
    ? `keeps the ${pic.hdr === "pq" ? "HDR10" : "HLG"} picture in 10 bits`
    : held !== null
      ? `keeps the ${pic.height}p picture H.264 would shrink to ${H264_TALLEST}p`
      : `a ${pic.height}p picture in fewer bits than H.264`;
  return { codec: hardware, why: `${NAMES[hardware]} decoded in hardware; ${gain}` };
}
