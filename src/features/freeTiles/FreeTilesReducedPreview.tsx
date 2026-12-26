// The Free Tiles surface with the system's reduced-motion preference on and
// tiles that would otherwise animate (P3.1, issue #25).
//
// An entry of its own: `nsh test` opens a *file*, and the window ids must not
// collide with the animated entry's, or both would be looked at as one.
import { mount } from "nsh";

import { FreeTilesPreview } from "./FreeTilesPreviewScreen";

/** The preview, with reduced motion. */
export function FreeTilesReducedPreview() {
  return (
    <FreeTilesPreview
      tileAnimate={true}
      reduceMotion={true}
      mode="mosaic"
      windowId="free-tiles-reduced-preview"
    />
  );
}

mount(() => (
  <FreeTilesReducedPreview />
));
