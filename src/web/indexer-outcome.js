// How one indexer answered a search or an RSS sync, in the words and the state the pages show:
// one that limits requests, or wasn't asked, hasn't failed.

// "resting": it said it's asked too often, so it's left alone for a while; "skipped": it has
// nothing of the kind searched for; "failed"; or "answered".
export function kindOf(outcome) {
  const error = outcome.error;
  if (!error) return "answered";
  if (error.startsWith("not asked: ") || /\banswered 429\b/.test(error)) return "resting";
  return error.startsWith("it has no ") ? "skipped" : "failed";
}

// Why it gave nothing, in a few words, for one that hasn't failed.
export function why(outcome) {
  const kind = kindOf(outcome);
  if (kind === "resting") {
    const again = /asked again (?:in|for) (.+)$/.exec(outcome.error)?.[1];
    return `it gets too many requests, so it's left alone${again ? ` for ${again}` : " for a while"}`;
  }
  return kind === "skipped" ? `not asked: ${outcome.error}` : outcome.error;
}

// "3 indexers: 2 answered with 49 results, 1 left alone for now."
export function counted(outcomes, results, words) {
  const n = (kind) => outcomes.filter((o) => kindOf(o) === kind).length;
  const rest = [
    n("resting") ? `${n("resting")} left alone for now` : null,
    n("skipped") ? `${n("skipped")} not asked` : null,
    n("failed") ? `${n("failed")} failed` : null,
  ].filter(Boolean);
  return `${words(outcomes.length, "indexer", "indexers")}: ${[`${n("answered")} answered with ${words(results, "result", "results")}`, ...rest].join(", ")}.`;
}
