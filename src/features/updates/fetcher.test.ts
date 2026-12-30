// The manifest fetch's timeout and error behaviour (P3.8, issue #32).
//
// A fake `FetchLike` stands in for the network, so these tests are offline and
// deterministic: no GitHub request, no 15 s wait, no rate limit. They pin the
// three things the update check depends on:
//
// 1. a stalled server is aborted by the timer, and the promise rejects with
//    the timeout reason (the same reason the manual dialog shows);
// 2. the timer is cleared on success, so nothing aborts later and a headless
//    test process never waits for a dead timer;
// 3. a non-2xx answer rejects before any body is parsed, and invalid JSON
//    rejects cleanly.

import { expect, test } from "nsh/test";

import {
  DEFAULT_MANIFEST_URL,
  UPDATE_FETCH_TIMEOUT_MS,
} from "./types";
import { fetchManifestJson, timeoutReason, type FetchLike } from "./fetcher";
import { isSafeHttpsUrl } from "./openUrlPort";

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

test("the release manifest URL and the 15 s timeout are the documented ones", () => {
  expect(UPDATE_FETCH_TIMEOUT_MS).toBe(15_000);
  expect(DEFAULT_MANIFEST_URL).toBe(
    "https://github.com/Wade11s/native-player/releases/latest/download/latest.json",
  );
});

test("a successful fetch parses JSON and clears its timer", async () => {
  let signal: AbortSignal | undefined;
  const fake: FetchLike = (url, init) => {
    signal = init.signal;
    expect(url).toBe(DEFAULT_MANIFEST_URL);
    expect(init.headers.accept).toBe("application/json");
    return Promise.resolve({
      ok: true,
      status: 200,
      json: () => Promise.resolve({ version: "0.2.0", tag: "v0.2.0" }),
    });
  };

  const value = (await fetchManifestJson(fake, DEFAULT_MANIFEST_URL, 30)) as {
    version: string;
  };
  expect(value.version).toBe("0.2.0");
  // The timer was cleared: waiting past it does not abort the finished fetch.
  await delay(80);
  expect(signal?.aborted).toBe(false);
});

test("a stalled fetch is aborted with the timeout reason", async () => {
  let signal: AbortSignal | undefined;
  const fake: FetchLike = (_url, init) => {
    signal = init.signal;
    return new Promise((_resolve, reject) => {
      init.signal.onabort = () => {
        reject(new Error("aborted by the test signal"));
      };
    });
  };

  const started = Date.now();
  let message = "";
  try {
    await fetchManifestJson(fake, DEFAULT_MANIFEST_URL, 20);
  } catch (error) {
    message = error instanceof Error ? error.message : String(error);
  }
  const elapsed = Date.now() - started;

  expect(message).toBe(timeoutReason(20));
  expect(message).toContain("timed out after");
  expect(signal?.aborted).toBe(true);
  expect(elapsed).toBeLessThan(1_000);
});

test("isSafeHttpsUrl rejects non-HTTPS and control-char URLs", () => {
  expect(isSafeHttpsUrl("https://github.com/Wade11s/native-player/releases/tag/v0.2.0")).toBe(true);
  expect(isSafeHttpsUrl("file:///System/Applications/Calculator.app")).toBe(false);
  expect(isSafeHttpsUrl("smb://evil.invalid/share")).toBe(false);
  expect(isSafeHttpsUrl("http://insecure.invalid/x")).toBe(false);
  expect(isSafeHttpsUrl("javascript:alert(1)")).toBe(false);
  expect(isSafeHttpsUrl("https://github.com/Wade11s/native-player\n")).toBe(false);
});

test("a non-2xx answer rejects before the body is parsed", async () => {
  let parsed = false;
  const fake: FetchLike = () =>
    Promise.resolve({
      ok: false,
      status: 404,
      json: () => {
        parsed = true;
        return Promise.resolve({});
      },
    });

  let message = "";
  try {
    await fetchManifestJson(fake, DEFAULT_MANIFEST_URL, 1_000);
  } catch (error) {
    message = error instanceof Error ? error.message : String(error);
  }
  expect(message).toContain("HTTP 404");
  expect(parsed).toBe(false);
});

test("invalid JSON rejects cleanly", async () => {
  const fake: FetchLike = () =>
    Promise.resolve({
      ok: true,
      status: 200,
      json: () => Promise.reject(new Error("invalid JSON at line 1")),
    });

  let message = "";
  try {
    await fetchManifestJson(fake, DEFAULT_MANIFEST_URL, 1_000);
  } catch (error) {
    message = error instanceof Error ? error.message : String(error);
  }
  expect(message).toContain("invalid JSON");
});
