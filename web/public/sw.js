// mise service worker: keeps the app shell, recipes and photos available when the network drops mid-recipe.
// Photos and the app's own files are named for their contents (a media id or a hashed file name never changes), so
// they are served from cache first; pages and recipe data try the network and fall back to the last copy, at once
// when the request fails and after a few seconds when it stalls, as it does on a weak signal. Account data
// (/api/v1/me, tokens, people, the plan and the list) is never cached here; the shopping list keeps its own copy in
// the app, cleared on signing out.
//
// Each build of the app registers this worker under its own name (/sw.js?build=…, from the hashed names of the
// files it loaded), so a new build installs a new worker, whose shell cache is named for that build; taking over, it
// drops every other build's. Recipes and photos are kept apart from the shell, so they outlast an update, and each
// keeps only its newest few hundred answers, so what is kept can't grow without end.
//
// Recipes and photos are a household's: the server gives each only what it may see, and a copy kept here is
// served without asking it. So the app has this worker forget them (the "forget" message) when someone signs
// out and when another household signs in on this browser.
//
// The API moved from /api to /api/v1, and the old addresses answer for one more release. This worker takes over
// at once (skipWaiting, clients.claim), so a page still running the app from before calls the old addresses
// through it: both read the same way, and a copy kept under one address serves the other, so updating loses no
// recipe kept offline. When the old addresses go (docs/deploy.md), drop them here; copies kept under them age out.
const BUILD = new URL(self.location.href).searchParams.get("build") ?? "dev";
const SHELL = `mise-shell-${BUILD}`;
const RECIPES = "mise-recipes";
const PHOTOS = "mise-photos";
/** How many answers each keeps, newest first: a few weeks of cooking from a phone, a few tens of megabytes. */
const LIMITS = { [RECIPES]: 500, [PHOTOS]: 300 };
/** How long a page or recipe waits for the network before answering from the cache, when there is a copy there. */
const PATIENCE = 3000;
/** How long it waits instead once a request has stalled, until the network answers again: a page asks for one
 * thing after another (a dish, then its version), and each shouldn't wait the whole while. */
const PATIENCE_STALLED = 500;
/** Whether the last request to stall hasn't been followed by an answer yet. */
let stalling = false;
const API = "/api/v1";
const OLD_API = "/api";
/** Recipe data, after the API's address: kept for offline use. Nothing else under the API is. */
const RECIPE_DATA = ["/dishes", "/variants/"];
const MEDIA = "/media/";
/** The message the app sends to have the kept recipes and photos forgotten. */
const FORGET = "forget";
/** How many times they have been forgotten: an answer asked for before the last time isn't kept. */
let forgotten = 0;

/** The part of an API address after /api/v1 or the old /api: "/dishes" for both "/api/v1/dishes" and
 * "/api/dishes"; null outside the API. */
function apiPath(pathname) {
  for (const prefix of [API, OLD_API]) {
    if (pathname === prefix) return "";
    if (pathname.startsWith(prefix + "/")) return pathname.slice(prefix.length);
  }
  return null;
}

/** The same API request at its other address, old or new, query included: a copy cached under either serves. */
function otherAddress(url, api) {
  const prefix = url.pathname.startsWith(API + "/") ? OLD_API : API;
  return prefix + api + url.search;
}

/** Keeps an answer in a cache. Recipes and photos keep only their newest `LIMITS`; keeping one again makes it the
 * newest, since a cache lists what it holds in the order it was put there. */
async function keep(name, req, res) {
  const cache = await caches.open(name);
  await cache.put(req, res);
  const limit = LIMITS[name];
  if (!limit) return;
  const held = await cache.keys();
  await Promise.all(held.slice(0, Math.max(0, held.length - limit)).map((r) => cache.delete(r)));
}

/** A copy kept in one cache, under the request's own address or its other one. */
async function kept(name, req, url, api) {
  const cache = await caches.open(name);
  return (
    (await cache.match(req)) ||
    (api !== null ? await cache.match(otherAddress(url, api)) : undefined)
  );
}

/** Network first: the network's answer when it comes in time, else the copy `fallback` finds. A request that
 * fails, or takes longer than `PATIENCE` (`PATIENCE_STALLED` while the network is stalling), answers from the copy;
 * with no copy, it waits for the network after all. A good answer is handed to `store`, even one that came too late
 * to be used. */
async function networkFirst(event, fallback, store) {
  const network = fetch(event.request).then((res) => {
    stalling = false;
    return res;
  });
  // Asked for now, while the event is live: the worker stays up for a late answer, to keep it for next time.
  event.waitUntil(
    network.then((res) => (res.ok ? store(res.clone()) : undefined)).catch(() => undefined),
  );
  const wait = stalling ? PATIENCE_STALLED : PATIENCE;
  const timedOut = new Promise((resolve) => setTimeout(resolve, wait, "stalled"));
  const first = await Promise.race([network.catch(() => null), timedOut]);
  if (first === "stalled") stalling = true;
  else if (first) return first;
  return (await fallback()) || network.catch(() => Response.error());
}

/** Moves the recipes and photos an older worker kept in its shell cache (before they had their own) to theirs. */
async function carryOver(name) {
  const old = await caches.open(name);
  for (const req of await old.keys()) {
    const api = apiPath(new URL(req.url).pathname);
    const res = api !== null && (await old.match(req));
    if (res) await keep(api.startsWith(MEDIA) ? PHOTOS : RECIPES, req, res);
  }
}

// The page and the scripts and styles it loads, so the app opens offline from the first visit on.
self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(SHELL).then(async (c) => {
      await c.addAll(["/", "/manifest.webmanifest", "/icon.svg"]);
      const page = await (await c.match("/")).text();
      await c.addAll([...new Set(page.match(/\/assets\/[^"']+/g) ?? [])]);
    }),
  );
  self.skipWaiting();
});

// Drops every other build's files, keeping what it had kept of recipes and photos.
self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys().then((names) =>
      Promise.all(
        names
          .filter((n) => n !== SHELL && n !== RECIPES && n !== PHOTOS)
          .map(async (n) => {
            await carryOver(n);
            await caches.delete(n);
          }),
      ),
    ),
  );
  self.clients.claim();
});

// Forget the recipes and photos kept so far; the app's own files stay, so it still opens offline.
self.addEventListener("message", (event) => {
  if (event.data !== FORGET) return;
  forgotten += 1;
  event.waitUntil(Promise.all([caches.delete(RECIPES), caches.delete(PHOTOS)]));
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  const api = apiPath(url.pathname);
  const recipe = api !== null && RECIPE_DATA.some((p) => api.startsWith(p));
  const photo = api !== null && api.startsWith(MEDIA);
  // Account and sign-in requests go straight to the network, never through a cache.
  if (api !== null && !recipe && !photo) return;
  // Asked for by whoever is signed in now: if the copies are forgotten before the answer comes, it isn't kept.
  const asked = forgotten;
  /** Keeps an answer for whoever asked, unless their copies were forgotten while it was on its way. */
  const keepFresh = (name, key) => (res) =>
    asked === forgotten ? keep(name, key, res) : Promise.resolve();

  if (photo || url.pathname.startsWith("/assets/")) {
    const name = photo ? PHOTOS : SHELL;
    event.respondWith(
      kept(name, req, url, api).then(async (hit) => {
        if (hit) return hit;
        const res = await fetch(req);
        if (res.ok) event.waitUntil(keepFresh(name, req)(res.clone()));
        return res;
      }),
    );
    return;
  }

  if (req.mode === "navigate") {
    // Every path is the same page, the app, kept under "/".
    event.respondWith(
      networkFirst(
        event,
        () => kept(SHELL, "/", url, null),
        (res) => keep(SHELL, "/", res),
      ),
    );
  } else if (recipe) {
    event.respondWith(
      networkFirst(event, () => kept(RECIPES, req, url, api), keepFresh(RECIPES, req)),
    );
  } else {
    // The manifest and icon: what the shell kept, when the network can't answer.
    event.respondWith(
      networkFirst(
        event,
        () => kept(SHELL, req, url, null),
        () => undefined,
      ),
    );
  }
});
