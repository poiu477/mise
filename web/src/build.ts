// Which build of the app this page runs, for the service worker: each build keeps its own files apart, and drops
// the last build's once it takes over.

/** A short name for a build, from the files the page loaded: their names carry a hash of their contents
 * ("/assets/index-B1x2y3.js"), so any change to the app gives another name. Order doesn't matter; "dev" when
 * there are none, as under the dev server. */
export function buildName(files: string[]): string {
  if (files.length === 0) return "dev";
  // FNV-1a over the sorted names, as 8 hex digits: short enough for a cache name, and a collision would only keep
  // one build's files a little longer.
  let hash = 0x811c9dc5;
  for (const c of [...files].sort().join(" ")) {
    hash ^= c.charCodeAt(0);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, "0");
}

/** The app's own files this page loaded, by path: its scripts and stylesheets under /assets/. */
export function loadedFiles(doc: Document): string[] {
  return [...doc.querySelectorAll<HTMLScriptElement | HTMLLinkElement>("script[src], link[href]")]
    .map((e) => new URL("src" in e ? e.src : e.href, doc.baseURI).pathname)
    .filter((p) => p.startsWith("/assets/"));
}
