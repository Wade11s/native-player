// The browser hand-off port (P3.8, issue #32).
//
// "Open Download Page" opens the GitHub **release page** in the user's
// browser through NSH's `openUrl`; the DMG is downloaded and installed by the
// user there, so Gatekeeper and the notarized signature stay in charge. The
// app never downloads or runs a binary, and a test never opens a browser: the
// controller takes this port, tests pass [`MemoryOpenUrlPort`], and the
// production factory [`createNshOpenUrlPort`] is only referenced by the shell.

import { openUrl } from "nsh";

/** Where a release page is opened. */
export interface OpenUrlPort {
  /** Open one URL; rejects when the platform cannot. */
  open(url: string): Promise<void>;
}

/** A recording fake: what a mounted test asserts on. */
export class MemoryOpenUrlPort implements OpenUrlPort {
  /** Every URL, in order. */
  readonly opened: string[] = [];

  open(url: string): Promise<void> {
    this.opened.push(url);
    return Promise.resolve();
  }
}

/** True when `url` is a syntactically safe `https://` URL without control or whitespace chars. */
export function isSafeHttpsUrl(url: string): boolean {
  return url.startsWith("https://") && !/[\s\x00-\x1f\x7f]/.test(url);
}

/** The production port over NSH's `openUrl`. Never constructed in tests. */
export function createNshOpenUrlPort(): OpenUrlPort {
  return {
    async open(url: string): Promise<void> {
      if (!isSafeHttpsUrl(url)) {
        throw new Error(`Refusing to open non-HTTPS URL: ${url}`);
      }
      await openUrl(url);
    },
  };
}
