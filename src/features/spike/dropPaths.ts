// External file-drop payload → local filesystem paths (P0.4, SPEC §10.5).
//
// `onFileDrop`'s payload (`.nsh/types/nsh/types.d.ts`):
//
//   { uris: string[]; mimeTypes: string[]; pagePosition?: { x, y };
//     files: { file, name, type, size, status }[]; links: string[] }
//
// On the macOS (and headless/Linux) backends `uris` holds `file:` URLs and
// `links` holds dropped `http:`/`https:` links; `files` is empty (it carries
// bytes on the web only). A `file:` URL is percent-encoded, so paths with
// spaces (`%20`), `#` (`%23`) and non-ASCII characters (`%E6%B5%8B`) must be
// decoded with the standard `fileURLToPath` — never by stripping `file://`
// by hand. P1.1's `intake_paths` receives these decoded paths once, and stats
// and scans folders on a worker thread.

import { fileURLToPath } from "url";

/** The fields of `onFileDrop` this decoder reads (the rest is ignored). */
export interface FileDropPayloadLike {
  /** `file:` URLs of the dropped local files/folders. */
  uris?: readonly string[] | null;
  /** Dropped `http:`/`https:` links (local-only scope: never passed to mpv). */
  links?: readonly string[] | null;
}

/** What a drop carries, split by what the local-only player can use. */
export interface DroppedPaths {
  /** Decoded absolute paths of the dropped local files and folders. */
  localPaths: string[];
  /** The `http:`/`https:` links (classified apart: local playback only). */
  links: string[];
  /** URIs of any other scheme, or malformed `file:` URLs. */
  rejected: string[];
}

/** `scheme:` of a URI, lower-cased (`""` without one). */
function schemeOf(uri: string): string {
  const colon = uri.indexOf(":");
  if (colon <= 0) return "";
  return uri.slice(0, colon).toLowerCase();
}

/**
 * Splits an `onFileDrop` payload into decoded local paths, web links and
 * rejected URIs. Order is kept.
 *
 * `fileURLToPath` (verified on NSH 0.10.1's LLRT runtime) is deliberately
 * lenient: a malformed escape (`file:///%zz`) decodes to the literal
 * `"/%zz"`, `file:` alone decodes to `"/"` and `file:relative/path` to
 * `"/relative/path"`. It throws only for a non-local host
 * (`file://nas/share`: "File URL host must be `localhost` or empty"), which
 * is rejected here. Because decoding validates no path, P1.1's `intake_paths`
 * must `stat` every decoded path (and scan folders) on its worker thread
 * before use — the decoder only turns URLs into the strings the rest of the
 * app treats as paths.
 */
export function extractDroppedLocalPaths(event: FileDropPayloadLike): DroppedPaths {
  const result: DroppedPaths = { localPaths: [], links: [], rejected: [] };
  for (const uri of event.uris ?? []) {
    if (schemeOf(uri) !== "file") {
      result.rejected.push(uri);
      continue;
    }
    try {
      result.localPaths.push(fileURLToPath(uri));
    } catch {
      result.rejected.push(uri);
    }
  }
  for (const link of event.links ?? []) {
    const scheme = schemeOf(link);
    if (scheme === "http" || scheme === "https") {
      result.links.push(link);
    } else {
      result.rejected.push(link);
    }
  }
  return result;
}

/** A one-line diagnostic for the spike's statistics pane. */
export function describeDroppedPaths(dropped: DroppedPaths): string {
  if (dropped.localPaths.length > 0) return dropped.localPaths.join("|");
  if (dropped.links.length > 0) return `links:${dropped.links.join("|")}`;
  return dropped.rejected.length === 0 ? "none" : `rejected:${dropped.rejected.join("|")}`;
}
