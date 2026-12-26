// The Free Tiles surface's headless test entry (P3.1, issue #25): the screen
// (`./FreeTilesPreviewScreen.tsx`) with tiles that animate and no reduced
// motion, mounted in its own window.
import { mount } from "nsh";

import { FreeTilesPreview } from "./FreeTilesPreviewScreen";

mount(() => (
  <FreeTilesPreview
    videos={[
      { id: "a", shape: 16 / 9 },
      { id: "b", shape: 4 / 3 },
      { id: "c", shape: 16 / 9 },
      { id: "d", shape: 1 },
    ]}
  />
));
