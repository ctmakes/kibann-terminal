import { describe, expect, it } from "vitest";
import { withLibrary } from "./vite-plugins";

// The cases of `pages_get_the_library_first` in crates/files/src/screens.rs:
// the dev server puts kibann.js where the app does.
describe("withLibrary", () => {
  it("puts the script first in the head", () => {
    expect(withLibrary("<!doctype html><html><head><title>x</title></head></html>")).toBe(
      '<!doctype html><html><head><script src="../kibann.js"></script><title>x</title></head></html>',
    );
  });

  it("goes after the doctype when there's no head or html", () => {
    expect(withLibrary("<!DOCTYPE html><div>hi</div>")).toBe('<!DOCTYPE html><script src="../kibann.js"></script><div>hi</div>');
  });

  it("goes after <html> without a head, and first without either", () => {
    expect(withLibrary('<html lang="en"><body>x</body></html>')).toBe(
      '<html lang="en"><script src="../kibann.js"></script><body>x</body></html>',
    );
    expect(withLibrary("<div>hi</div>")).toBe('<script src="../kibann.js"></script><div>hi</div>');
  });
});
