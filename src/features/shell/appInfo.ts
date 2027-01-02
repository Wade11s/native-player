// Small constants the root shell needs without importing JSON modules
// (`.nsh/tsconfig.json` does not enable `resolveJsonModule`).
// `APP_VERSION` mirrors `nsh.json` `"version"` (checked by the scenario script);
// `NSH_VERSION` mirrors the pinned NSH toolchain (`ci.yml` and `AGENTS.md`).

export const APP_VERSION = "0.1.0";
export const NSH_VERSION = "0.12.0";
export const ISSUES_URL = "https://github.com/Wade11s/native-player/issues";
export const REPOSITORY_URL = "https://github.com/Wade11s/native-player";
