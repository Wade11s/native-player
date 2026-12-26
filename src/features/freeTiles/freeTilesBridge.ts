// The production `FreeTilesPort`: `player-core`'s `FreeTilesEngine` nshm
// (P3.1, issue #25).
//
// One thin wrapper: the module answers JSON envelopes, this unwraps them and
// throws a refusal. The layouts live in Rust module scope, so a TSX hot reload
// keeps them, and a drag session survives a re-render because its state is the
// engine's, not a signal's.

import { FreeTilesEngine } from "player-core";

import type {
  CreateLayoutRequest,
  FreeTilesAction,
  FreeTilesPort,
  FreeTilesSnapshot,
  GridStateJson,
  ModeLayout,
  ModesLayoutRequest,
} from "./types";

interface Envelope<T> {
  ok: boolean;
  value?: T;
  error?: string;
}

/** Unwrap an engine answer, throwing what it refused with. */
function unwrap<T>(answer: string): T {
  const envelope = JSON.parse(answer) as Envelope<T>;
  if (envelope.ok !== true || envelope.value === undefined) {
    throw new Error(envelope.error ?? "the Free Tiles engine refused the call");
  }
  return envelope.value;
}

/** The engine as a port. */
export function createBridgeFreeTilesPort(): FreeTilesPort {
  return {
    modesLayout(request: ModesLayoutRequest): ModeLayout {
      return unwrap<ModeLayout>(FreeTilesEngine.modesLayout(JSON.stringify(request)));
    },
    create(request: CreateLayoutRequest): { handle: string; snapshot: FreeTilesSnapshot } {
      return unwrap<{ handle: string; snapshot: FreeTilesSnapshot }>(
        FreeTilesEngine.create(JSON.stringify(request)),
      );
    },
    snapshot(handle: string): FreeTilesSnapshot {
      return unwrap<FreeTilesSnapshot>(FreeTilesEngine.snapshot(handle));
    },
    apply(handle: string, action: FreeTilesAction): FreeTilesSnapshot {
      return unwrap<FreeTilesSnapshot>(FreeTilesEngine.apply(handle, JSON.stringify(action)));
    },
    stateJson(handle: string): GridStateJson {
      return unwrap<GridStateJson>(FreeTilesEngine.stateJson(handle));
    },
    sizeSteppable(handle: string, id: string, way: 1 | -1): boolean {
      return unwrap<boolean>(
        FreeTilesEngine.shapesSizeSteppable(handle, JSON.stringify({ id, way })),
      );
    },
    destroy(handle: string): boolean {
      return FreeTilesEngine.destroy(handle);
    },
    activeDragCount(): number {
      return FreeTilesEngine.activeDragCount();
    },
  };
}

/** A handle at a point, and what of the tile is there (a stateless engine
 * call: the surface asks before it starts a drag). */
export function handleAt(request: {
  tiles: { id: string; box: number[] }[];
  x: number;
  y: number;
  width: number;
  height: number;
  lockedIds: string[];
  isLockedHeld: boolean;
}): { id: string; handle: [number, number]; handleName: string } | null {
  return unwrap<{ id: string; handle: [number, number]; handleName: string } | null>(
    FreeTilesEngine.handleAt(JSON.stringify(request)),
  );
}

/** The tiles a Mosaic drag sees, from all the tiles and the locked ids
 * (upstream's `tile_drag_of` filter, stateless). */
export function mosaicDragTiles(request: {
  tiles: { id: string; box: number[] }[];
  hero: string;
  lockedIds: string[];
}): [string, number[]][] {
  return unwrap<[string, number[]][]>(FreeTilesEngine.mosaicDragTiles(JSON.stringify(request)));
}
