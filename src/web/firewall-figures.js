// The Firewall page's figures (firewall-page.js, firewall-rules.js), worked out apart from
// drawing them.

const HOUR = 3600;

// The hours a period is drawn as: the last 24 hours one by one, or the last seven days as the
// days they fall on here. Each has its start, what was sent in it and how that went; `purpose`
// narrows it to one.
export function columns(hours, period, purpose = "", now = new Date()) {
  const starts = [];
  if (period === "week") {
    for (let back = 6; back >= 0; back--) starts.push(new Date(now.getFullYear(), now.getMonth(), now.getDate() - back).getTime() / 1000);
  } else {
    const last = Math.floor(now.getTime() / 1000 / HOUR) * HOUR;
    for (let back = 23; back >= 0; back--) starts.push(last - back * HOUR);
  }
  const cols = starts.map((at) => ({ at, requests: 0, failed: 0, refused: 0 }));
  for (const hour of hours) {
    const col = cols.findLast((c) => c.at <= hour.at);
    if (!col) continue;
    for (const p of hour.purposes) {
      if (purpose && p.purpose !== purpose) continue;
      for (const what of ["requests", "failed", "refused"]) col[what] += p[what];
    }
  }
  return cols;
}

// How much each purpose sent since `from`, the most first; those with nothing left out.
export function byPurpose({ purposes, hours }, from) {
  const total = new Map(purposes.map((p) => [p.key, { ...p, requests: 0, refused: 0 }]));
  for (const hour of hours) {
    if (hour.at < from) continue;
    for (const p of hour.purposes) {
      const t = total.get(p.purpose);
      if (!t) continue;
      t.requests += p.requests;
      t.refused += p.refused;
    }
  }
  return [...total.values()].filter((t) => t.requests || t.refused).sort((a, b) => b.requests - a.requests || b.refused - a.refused);
}

// Every address of every purpose in one list, those that want a look first: refused ones, then
// those in use, then the rest that are allowed. What nothing uses comes last, `idle`.
export function addresses(purposes) {
  const all = purposes.flatMap((p) => p.hosts.map((host) => ({ ...host, purpose: p.key, name: p.name })));
  const rank = (a) => (a.refused && !a.allowed ? 0 : a.in_use ? 1 : a.allowed ? 2 : 3);
  return all.map((a) => ({ ...a, idle: rank(a) === 3 })).sort((a, b) => rank(a) - rank(b));
}

// `*.example.org` covers every name under it, not itself.
const covers = (pattern, host) => pattern === host || (pattern.startsWith("*.") && host.length > pattern.length - 1 && host.endsWith(pattern.slice(1)));

// The addresses in use that aren't ticked, nor covered by one that is: they'd stop working.
export function wouldStop(list, ticked) {
  return list.filter((a) => a.in_use && !ticked(a) && !list.some((b) => b.purpose === a.purpose && ticked(b) && covers(b.host, a.host)));
}

// What saving sends: only what differs from how it stands.
export function changed(list, ticked) {
  const named = ({ purpose, host }) => ({ purpose, host });
  return {
    allow: list.filter((a) => ticked(a) && !a.allowed).map(named),
    forbid: list.filter((a) => !ticked(a) && a.allowed).map(named),
  };
}

// A request's parameters in a line: "query = a song", and how many were left out.
export function parameters(query) {
  const shown = query.filter((q) => q.value !== null).map((q) => `${q.name} = ${q.value}`);
  const out = query.length - shown.length;
  if (out) shown.push(`${out} left out`);
  return shown.join(", ");
}
