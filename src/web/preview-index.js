// Retry-After can be a delay in seconds or an HTTP date. A longer wait
// than we can honor automatically must leave the decision to the viewer.
function retryDelay(headers) {
  const value = headers?.get("Retry-After")?.trim();
  if (!value) return 0;
  if (/^\d+$/.test(value)) return Number(value);
  const date = Date.parse(value);
  return Number.isFinite(date) ? Math.max(0, Math.ceil((date - Date.now()) / 1000)) : 0;
}

// Probe only the next box after media data in a conventional MP4. A
// front-loaded index, unknown layout or malformed length gives no advice.
function nextBox(prefix, size) {
  const view = new DataView(prefix.buffer);
  for (let at = 0; at + 8 <= prefix.length;) {
    const kind = String.fromCharCode(...prefix.subarray(at + 4, at + 8));
    let length = view.getUint32(at), header = 8;
    if (length === 1) {
      if (at + 16 > prefix.length) return;
      length = Number(view.getBigUint64(at + 8));
      header = 16;
    }
    if (length < header || length > size - at) return;
    const end = at + length;
    if (!at) {
      if (kind !== "ftyp" || length < header + 8 || length % 4) return;
    } else if (kind === "mdat") {
      const remaining = size - end;
      if (length > header && end >= prefix.length && end > size / 2 &&
          remaining >= 8 && remaining <= 16 * 1024 * 1024) return `bytes=${end}-${end + 7}`;
      return;
    } else if (!["free", "wide", "skip"].includes(kind)) return;
    at = end;
  }
}

async function indexRange(response) {
  const headers = response.headers;
  const size = Number(/^bytes 0-255\/(\d+)$/.exec(headers.get("Content-Range"))?.[1]);
  if (response.status !== 206 || headers.get("Content-Type") !== "video/mp4" ||
      !Number.isSafeInteger(size) || size <= 256 || headers.get("Content-Length") !== "256" ||
      headers.has("Content-Encoding") || !response.body) return;
  const reader = response.body.getReader();
  const prefix = new Uint8Array(256);
  try {
    for (let n = 0; n < prefix.length;) {
      const { value, done } = await reader.read();
      if (done || !value.length || value.length > prefix.length - n) return;
      prefix.set(value, n);
      n += value.length;
    }
    return nextBox(prefix, size);
  } finally { reader.releaseLock(); }
}

// A native media error hides the failing request. Check the likely index
// before spending more reloads on a missing piece. A prediction is never
// enough to extend retries. Require a pending reply from the range route.
export async function checkPreview(path, signal, firstByte, inspect, tail, gap, advance = 0) {
  const request = range => fetch(`/api/v1${path}`, {
    method: range ? "GET" : "HEAD", headers: range ? { Range: range } : gap ? { "X-Melete-Check-Gap": "1" } : {},
    credentials: "same-origin", mode: "same-origin", redirect: "error", cache: "no-store", signal,
  });
  let response = await request(tail || (inspect ? "bytes=0-255" : firstByte ? "bytes=0-0" : null));
  if (inspect && !tail) {
    const predicted = await indexRange(response);
    if (predicted) {
      response.body.cancel().catch(() => {});
      signal.throwIfAborted();
      response = await request(predicted);
      if (response.status === 503 && response.headers.get("Retry-After") === "2") tail = predicted;
    }
  }
  response.body?.cancel().catch(() => {});
  const deferred = gap && !inspect && !tail && !firstByte &&
    response.status === 503 && response.headers.get("Retry-After") === "2";
  // A generic 503 may come from a proxy. Only the pending response
  // from the range route can put an early check back on its old timing.
  const retryMedia = deferred && advance > 0 && response.headers.get("Accept-Ranges") === "bytes";
  signal.throwIfAborted();
  return { status: response.status, minimum: retryDelay(response.headers), tail, deferred, retryMedia };
}

// The HEAD timeout has ended. Wait out the saved time before the usual
// authenticated media GET. The caller checks for cancellation on wake.
export function waitForReopen(signal, seconds) {
  return new Promise(resolve => {
    const timer = setTimeout(resolve, seconds * 1000);
    signal.addEventListener("abort", () => { clearTimeout(timer); resolve(); }, { once: true });
  });
}
