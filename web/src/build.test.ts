import { describe, expect, it } from "vitest";
import { buildName } from "./build";

describe("buildName", () => {
  it("names a build by its files, in any order", () => {
    const files = ["/assets/index-B1x2y3.js", "/assets/index-C4d5e6.css"];
    expect(buildName(files)).toMatch(/^[0-9a-f]{8}$/);
    expect(buildName([...files].reverse())).toBe(buildName(files));
  });

  it("names another build differently when any one file changes", () => {
    const before = buildName(["/assets/index-B1x2y3.js", "/assets/index-C4d5e6.css"]);
    expect(buildName(["/assets/index-B1x2y3.js", "/assets/index-C4d5e7.css"])).not.toBe(before);
    expect(buildName(["/assets/index-B1x2y4.js", "/assets/index-C4d5e6.css"])).not.toBe(before);
  });

  it("calls a page that loaded none of the app's files a dev build", () => {
    expect(buildName([])).toBe("dev");
  });
});
