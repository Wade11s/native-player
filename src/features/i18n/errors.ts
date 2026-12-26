// What went wrong, said plainly, with the technical text kept apart (P3.4,
// issue #28).
//
// Upstream's `gridplayer/utils/error_txts.py` does the same thing: the user
// sees a short, translated tag of where it broke (`where_file_txt()` is
// `translate("Video Error", "File")`) while the raw error text stays available
// for the Details view. This module keeps that pair explicit
// (`ErrorDetails.technicalDetails`), so a test can prove the friendly message
// follows the language while the mpv string does not change.

import { tc, tSource } from "./t";

/** Where playback or a list failed, as upstream's `Video Error` context has it. */
export type ErrorKind =
  | "file"
  | "network"
  | "server"
  | "player"
  | "certificate"
  | "proxy"
  | "link"
  | "list";

/** The Qt context upstream translates these tags in. */
export const ERROR_CONTEXT = "Video Error";

/** The upstream source string of each kind. */
const ERROR_SOURCES: Record<ErrorKind, string> = {
  file: "File",
  network: "Network",
  server: "Server",
  player: "Player",
  certificate: "Certificate",
  proxy: "Proxy",
  link: "Link",
  list: "List",
};

/** A friendly message and the technical text behind it. */
export interface ErrorDetails {
  /** The translated, user-facing sentence (never a raw key or marker). */
  message: string;
  /** The raw technical text (an mpv error, a path), verbatim. */
  technicalDetails: string;
}

/** The friendly text of a failure kind, in the language the app shows. */
export function friendlyErrorText(kind: ErrorKind): string {
  return tc(ERROR_CONTEXT, ERROR_SOURCES[kind]);
}

/**
 * The pair a cell shows: the translated friendly message and the technical
 * text unchanged. An empty technical text is filled with the friendly message
 * so the Details view never shows a blank line.
 */
export function errorDetails(kind: ErrorKind, technicalDetails: string): ErrorDetails {
  const technical = technicalDetails.trim();
  const message = friendlyErrorText(kind);
  return { message, technicalDetails: technical === "" ? message : technicalDetails };
}

/** The friendly text of an unknown error, with the cell's default kind. */
export function friendlyErrorTextFor(error: unknown, kind: ErrorKind = "player"): string {
  if (typeof error === "string" && error.trim() !== "") {
    // A source string the app already has (a translated message): prefer it.
    return tSource(error);
  }
  return friendlyErrorText(kind);
}
