// The overlay's test-id convention (P1.6, issue #12), in one place so a grid
// of cells can be read apart.
//
// Every layer of a cell's overlay names itself `<base>-<cell>`, where `<base>`
// is what the layer is and `<cell>` is the id the shell passed to
// `CellOverlay` (`testID`): `overlay-chrome-a`, `overlay-seek-a`,
// `mark-loud-a`, `overlay-line-a`, `overlay-loading-a`, `overlay-error-a`,
// `overlay-notice-a`. Without a cell id the base stands alone, so a single
// cell mounted on its own (a gallery, a test host) keeps the plain name.
//
// The suffix matters: a real grid has several cells showing marks and loading
// chips at once, and an unsuffixed `mark-paused` would name all of them.
// `Overlay.native.test.tsx` asserts the convention with two cells on screen.

/** A layer's test id for one cell: `<base>-<cellId>`, or `<base>` alone. */
export function cellTestId(base: string, cellId: string | undefined): string {
  return cellId === undefined || cellId.length === 0 ? base : `${base}-${cellId}`;
}
