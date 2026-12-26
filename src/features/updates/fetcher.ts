// The manifest fetch: a 15 s `AbortController` timeout over `fetch` (P3.8,
// issue #32).
//
// The production wrapper [`fetchLatestManifest`] is the only place that calls
// the global `fetch`. Every test calls [`fetchManifestJson`] with an injected
// `FetchLike`, so a `nsh test` run never touches the network, never depends on
// GitHub being up and never races a real timeout. The two behaviours a test
// pins:
//
// 1. **A stalled server is aborted, not awaited forever.** The timer aborts
//    the signal and the returned promise rejects with the timeout reason; a
//    fetch implementation that rejects on `"abort"` (as NSH's does) is the
//    real contract.
// 2. **The timer is always cleared.** `clearTimeout` runs in `finally`, so a
//    fast answer leaves no pending timer behind — which is what keeps a
//    headless test process from hanging and the app from waking up for a check
//    it already finished.
//
// A non-2xx answer rejects before any JSON is parsed, and invalid JSON rejects
// with a parse error: the caller turns either into the manual check's polite
// message or the automatic check's log line.

import { DEFAULT_MANIFEST_URL, UPDATE_FETCH_TIMEOUT_MS } from "./types";

/** The narrow response shape the fetch helper needs (a fake can provide it). */
export interface FetchResponseLike {
  ok: boolean;
  status: number;
  json(): Promise<unknown>;
}

/** The narrow fetch shape: a URL and the request init with the abort signal. */
export type FetchLike = (
  url: string,
  init: { signal: AbortSignal; headers: Record<string, string> },
) => Promise<FetchResponseLike>;

/** What the controller needs from a manifest source. */
export interface ManifestFetcher {
  /** The manifest's JSON value; rejects on a network, timeout, status or JSON
   * failure. */
  fetchManifest(): Promise<unknown>;
}

/** The timeout message, the one reason a test matches on. */
export function timeoutReason(timeoutMs: number): string {
  return `the update check timed out after ${Math.round(timeoutMs / 1000)}s`;
}

/**
 * Fetch one manifest with a hard timeout.
 *
 * `fetchImpl` is injected on purpose (see the module docs); `timeoutMs` is a
 * parameter so a test can use 20 ms instead of 15 s.
 */
export async function fetchManifestJson(
  fetchImpl: FetchLike,
  url: string,
  timeoutMs: number,
): Promise<unknown> {
  const controller = new AbortController();
  let timer: number | undefined;

  const timeout = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => {
      // Reject first so the timeout reason wins the race; the abort then also
      // cancels the platform request and any later body read.
      reject(new Error(timeoutReason(timeoutMs)));
      controller.abort();
    }, timeoutMs);
  });

  try {
    const response = await Promise.race([
      fetchImpl(url, {
        signal: controller.signal,
        headers: { accept: "application/json" },
      }),
      timeout,
    ]);
    if (!response.ok) {
      throw new Error(`the update server answered HTTP ${response.status}`);
    }
    return await Promise.race([response.json(), timeout]);
  } finally {
    if (timer !== undefined) {
      clearTimeout(timer);
    }
  }
}

/** The production manifest fetch (global `fetch`, real network). Never called
 * by a test: the controller takes a [`ManifestFetcher`] port. */
export async function fetchLatestManifest(
  url: string = DEFAULT_MANIFEST_URL,
  timeoutMs: number = UPDATE_FETCH_TIMEOUT_MS,
): Promise<unknown> {
  return fetchManifestJson(
    (target, init) => fetch(target, init) as unknown as Promise<FetchResponseLike>,
    url,
    timeoutMs,
  );
}

/** The production port: one function, no shared state. */
export function createNshManifestFetcher(
  url: string = DEFAULT_MANIFEST_URL,
  timeoutMs: number = UPDATE_FETCH_TIMEOUT_MS,
): ManifestFetcher {
  return {
    fetchManifest(): Promise<unknown> {
      return fetchLatestManifest(url, timeoutMs);
    },
  };
}
