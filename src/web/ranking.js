// Your ranking (#/stats/anime/ranking…): what you've finished, in your own order. One title is
// asked about at a time: how it was, then which of two you liked more, until its place is found
// (`POST /me/rankings/{kind}/{id}`, sent every answer so far each time, so Undo is one answer
// less). Beside it the list, best first, with the scores and tiers its order gives; under it,
// what's finished and not ranked yet. Always optional, and only yours to see.

import { art } from "/web/cards.js";
import { SignedOut, announce, api, h, number, plural, show } from "/web/lib.js";
import { emptyState, failed, hold, placeholders, release } from "/web/page-parts.js";

// Each stats page's list: how the server names it, and its heading, nouns and empty words.
const LISTS = {
  movies: { list: "movies", title: "Your movies, in order", many: "movies", finish: "Watch a movie to its end" },
  shows: { list: "shows", title: "Your shows, in order", many: "shows", finish: "Watch every episode of a show" },
  anime: { list: "anime", title: "Your anime, in order", many: "anime", finish: "Watch every episode of an anime" },
  books: { list: "books", title: "Your books, in order", many: "books", finish: "Read a book to its end" },
  music: { list: "albums", title: "Your albums, in order", many: "albums", finish: "Play every song of an album" },
};
const FEELINGS = [["liked", "I liked it"], ["fine", "It was fine"], ["disliked", "I didn't like it"]];
const TIERS = ["S", "A", "B", "C", "D"];
const WHERE = { movie: "#/movies/", series: "#/series/", album: "#/music/albums/" };
// What's waiting to be ranked, shown at a time.
const WAITING = 12;

const same = (a, b) => a.kind === b.kind && a.id === b.id;

function picture(title) {
  const box = art(title.poster, title.title);
  if (title.kind === "album") box.classList.add("square");
  return box;
}

// A title's name, leading to its page; books have none of their own.
function named(title) {
  const by = title.by ?? (title.year ? String(title.year) : null);
  const href = WHERE[title.kind] && `${WHERE[title.kind]}${title.id}`;
  return h(
    "div",
    {},
    href ? h("a", { href, class: "clip", title: title.title }, title.title) : h("span", { class: "clip", title: title.title }, title.title),
    by ? h("span", { class: "meta clip" }, by) : null,
  );
}

export async function rankingPage(kind, ctx) {
  const about = LISTS[kind];
  const back = h("a", { class: "ranking-back", href: `#/stats/${kind}` }, "Back to your stats");
  const head = h("header", { class: "ranking-head" }, back, h("h1", {}, about.title), h("p", {}, "Ranking is always optional, and only you see it."));
  const body = h("div", { class: "ranking" }, placeholders("your ranking"));
  show(about.title, head, body);

  let ranked = [];
  let waiting = { total: 0, items: [] };
  // Put off for now, while the page is open.
  const later = [];
  // What's asked about: its title, the feeling chosen and answers so far, the question or place.
  let now = null;
  let tiers = false;

  const load = async () => {
    const [list, unranked] = await Promise.all([api(`/me/rankings?list=${about.list}`), api(`/me/rankings/unranked?list=${about.list}&limit=100`)]);
    [ranked, waiting] = [list.items, unranked];
  };
  const next = () => waiting.items.map((i) => i.title).find((t) => !later.some((l) => same(l, t))) ?? null;
  const ask = (title) => {
    now = title && { title, feeling: null, answers: [], question: null, place: null };
  };

  const panel = h("section", { class: "ranking-ask", "aria-labelledby": "ranking-question" });
  const order = h("section", { class: "ranking-order", "aria-labelledby": "ranking-list" });
  const rest = h("section", { class: "ranking-waiting", "aria-labelledby": "ranking-waiting" });

  // Asks the server with one answer more or fewer; what was on screen stays if it fails.
  const send = async (button, feeling, answers) => {
    if (!hold(button)) return;
    const { title } = now;
    try {
      const step = await api(`/me/rankings/${title.kind}/${title.id}`, { method: "POST", body: { feeling, answers } });
      if (!ctx.current()) return;
      now = { title, feeling, answers, question: step.question, place: step.ranked };
      if (step.ranked) await load();
      if (ctx.current()) draw(true);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      if (!ctx.current()) return;
      if (err.status === 400) {
        // The list changed meanwhile, on another device: these answers fit it no more.
        ask(title);
        draw(true);
        announce("Your ranking changed meanwhile, so this one starts again.");
        return;
      }
      release(button);
      announce(`Couldn't rank it: ${err.message}`);
    }
  };
  const take = async (button, title) => {
    if (!hold(button)) return;
    try {
      await api(`/me/rankings/${title.kind}/${title.id}`, { method: "DELETE" });
      later.push(title);
      await load();
      if (!ctx.current()) return;
      announce(`${title.title} is out of your ranking`);
      ask(next());
      draw(true);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      release(button);
      announce(`Couldn't take it out: ${err.message}`);
    }
  };

  const press = (words, onclick, extra = "quiet") => {
    const button = h("button", { type: "button", class: extra }, words);
    button.addEventListener("click", () => onclick(button));
    return button;
  };
  const undo = () => press("Undo", (b) => (now.answers.length ? send(b, now.feeling, now.answers.slice(0, -1)) : (ask(now.title), draw(true))));
  const putOff = () =>
    press("Ask me later", () => {
      later.push(now.title);
      ask(next());
      draw(true);
    });

  // The panel's heading, what's said under it, and its parts, for where the asking has got to.
  const asking = () => {
    if (!now) {
      return ranked.length || waiting.total
        ? ["Nothing to ask about", waiting.total ? "Everything else is put off for now. Choose one below when you like." : `${about.finish} and it can be ranked here.`]
        : ["Nothing to rank yet", `${about.finish} and it can be ranked here.`];
    }
    const { title, feeling, answers, question, place } = now;
    if (place) {
      const following = next();
      const actions = [following && press(`Next: ${following.title}`, () => (ask(following), draw(true)), null), undo(), press("Take it out", (b) => take(b, title))];
      return [
        `${title.title} is number ${number.format(place.place)}`,
        ranked.length === 1
          ? "It's the first in your ranking. The next one is held against it."
          : `Out of ${number.format(ranked.length)} ${about.many}. Its score is ${place.score.toFixed(1)}, worked out from its place.`,
        h("div", { class: "ranking-one" }, picture(title), h("div", { class: "row-actions" }, actions)),
      ];
    }
    if (question) {
      const choice = (of, prefer) => {
        const button = h("button", { type: "button", class: "ranking-choice" }, picture(of), h("span", {}, of.title));
        button.addEventListener("click", () => send(button, feeling, [...answers, { than: question.than, prefer }]));
        return button;
      };
      return [
        "Which did you like more?",
        `${plural(question.left, "question", "questions")} left at most.`,
        h("div", { class: "ranking-two" }, choice(title, "this"), choice(question.title, "that")),
        h("div", { class: "row-actions" }, press("Too close to call", (b) => send(b, feeling, [...answers, { than: question.than, prefer: "neither" }])), undo(), putOff()),
      ];
    }
    const held = ranked.some((r) => same(r.title, title));
    return [
      `How was ${title.title}?`,
      [title.by, title.year].filter(Boolean).join(", ") || null,
      h("div", { class: "ranking-one" }, picture(title), h("div", { class: "ranking-feelings" }, FEELINGS.map(([key, words]) => press(words, (b) => send(b, key, []))))),
      h("div", { class: "row-actions" }, held ? [press("Take it out", (b) => take(b, title)), press("Leave it where it is", () => (ask(next()), draw(true)))] : putOff()),
    ];
  };

  const drawPanel = (focus) => {
    const [heading, words, ...parts] = asking();
    // The heading takes the focus, not an answer: a second press of Enter answers nothing.
    const title = h("h2", { id: "ranking-question", tabindex: "-1" }, heading);
    panel.replaceChildren(...[title, words && h("p", { class: "ranking-words" }, words), ...parts].filter(Boolean));
    if (focus) title.focus({ preventScroll: true });
    if (focus && panel.getBoundingClientRect().top < 0) panel.scrollIntoView({ block: "start" });
  };

  const drawOrder = () => {
    const views = [["List", false], ["Tiers", true]].map(([words, on]) => {
      const button = press(words, () => {
        tiers = on;
        drawOrder();
        order.querySelector('[aria-pressed="true"]').focus();
      });
      button.setAttribute("aria-pressed", String(tiers === on));
      return button;
    });
    const isNew = (r) => now?.place && same(r.title, now.title);
    const list = () =>
      h(
        "ol",
        { class: "ranking-list" },
        ranked.map((r) =>
          h(
            "li",
            { class: isNew(r) ? "new" : null },
            h("span", { class: "ranking-place" }, number.format(r.place)),
            picture(r.title),
            named(r.title),
            h("span", { class: "ranking-score" }, h("span", { class: "visually-hidden" }, "score "), r.score.toFixed(1)),
            change(r.title),
          ),
        ),
      );
    const byTier = () =>
      h(
        "dl",
        { class: "ranking-tiers" },
        TIERS.map((tier) => {
          const of = ranked.filter((r) => r.tier === tier);
          const tile = (r) => {
            const href = WHERE[r.title.kind] && `${WHERE[r.title.kind]}${r.title.id}`;
            return h(href ? "a" : "span", { href: href ?? null, title: r.title.title }, picture(r.title), h("span", { class: "visually-hidden" }, r.title.title));
          };
          return h("div", {}, h("dt", {}, tier), h("dd", {}, of.length ? of.map(tile) : h("span", { class: "note" }, "Nothing here")));
        }),
      );
    order.replaceChildren(
      h("div", { class: "section-head" }, h("h2", { id: "ranking-list" }, "Your ranking"), h("div", { class: "row-actions", role: "group", "aria-label": "Show as" }, views)),
      tiers ? byTier() : list(),
    );
  };
  const change = (title) => {
    const button = press("Change", () => (ask(title), draw(true)), "tertiary");
    button.setAttribute("aria-label", `Change ${title.title}'s place`);
    return button;
  };

  const drawWaiting = () => {
    const titles = waiting.items.map((i) => i.title).filter((t) => !now || !same(t, now.title));
    const items = titles.slice(0, WAITING).map((title) => {
      const button = press("Rank it", () => (ask(title), draw(true)));
      button.setAttribute("aria-label", `Rank ${title.title}`);
      return h("li", {}, picture(title), named(title), button);
    });
    rest.hidden = !items.length;
    const more = waiting.total - (waiting.items.length - titles.length) - items.length;
    rest.replaceChildren(
      h("h2", { id: "ranking-waiting" }, "Not ranked yet"),
      h("ul", { class: "ranking-list" }, items),
      more > 0 ? h("p", { class: "note" }, `And ${number.format(more)} more, once these are ranked.`) : "",
    );
  };

  function draw(focus = false) {
    if (!ranked.length && !waiting.total) {
      body.replaceChildren(emptyState(`Nothing to rank yet. ${about.finish} and it can be ranked here.`, { href: `#/stats/${kind}`, label: "Back to your stats" }));
      return;
    }
    drawPanel(false);
    order.hidden = !ranked.length;
    drawOrder();
    drawWaiting();
    if (!panel.isConnected) body.replaceChildren(h("div", {}, panel, rest), order);
    if (focus) drawPanel(true);
  }

  const start = async () => {
    try {
      await load();
      if (!ctx.current()) return;
      ask(next());
      draw();
    } catch (err) {
      if (err instanceof SignedOut) throw err;
      if (ctx.current()) body.replaceChildren(failed("your ranking", err, () => start().catch(() => ctx.signedOut())));
    }
  };
  await start();
}
