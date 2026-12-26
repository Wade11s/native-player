//! One Free Tiles layout's whole state: the page, the tiles, the locks and
//! their homes, the Mosaic arrange loop, Undo, and the `.gpls` `GridState`
//! conversion both ways.
//!
//! This is the manager half of upstream GridPlayer's
//! `gridplayer/player/managers/grid.py` (commit `0d39520`), GPL-3.0-or-later,
//! reduced to what a layout is: `_make_free` (a cell's box becomes a tile on a
//! page the area's size), `grid_state`/`_load_grid_state` (lines 436-525),
//! `_arranged`/`_arranged_giving`/`_to_arrange`/`_as_boxes` (lines 1625-1850)
//! and `tile_drag_of` (`player/managers/free_tiles.py` lines 285-297). No Qt,
//! no timers: the shell decides when an arrange is due, this module answers
//! what it is.

use std::collections::BTreeMap;

use crate::layout::boxes::Box;
use crate::layout::flow::{FlowLayout, FlowMode, DEFAULT_SHAPE};
use crate::layout::grid::GridLayout;
use crate::layout::boxes::Weights;
use crate::playlist::enums::{GridMode, TileOverlap, TileResize, TileSnap};
use crate::playlist::model::{Extra, GridState, GridTile, LockedHome};

use super::arrange::{ArrangeCache, arrange_around, arrange_giving};
use super::fit_shapes::{ShapesFitter, sized};
use super::free_tiles::{FreeTiles, get_rect};
use super::tile_drag::TileDrag;
use super::types::{Handle, Rect};

/// What one layout computes for a requested mode: the boxes, the mode that
/// was asked for, and whether the app had to fall back.
#[derive(Debug, Clone, PartialEq)]
pub struct ModeLayout {
    /// The mode asked for, as its `.gpls` string.
    pub mode: &'static str,
    /// Every video's box, in the order the mode reads them.
    pub boxes: Vec<(String, Box)>,
    /// Whether the mode could not be honoured. Never set by this crate: all
    /// six grid modes have a real layout (issue #25's acceptance criterion).
    pub is_fallback: bool,
    /// What the user is shown about the fallback, if any.
    pub notice: Option<String>,
}

impl ModeLayout {
    /// A real layout of this mode.
    fn new(mode: GridMode, boxes: Vec<(String, Box)>) -> Self {
        Self {
            mode: mode.as_str(),
            boxes,
            is_fallback: false,
            notice: None,
        }
    }
}

/// The six grid modes' layouts, all real (issue #25: no fallback notice for
/// any of them).
///
/// `auto_rows`, `auto_cols`, `auto_shapes` and `fixed` are P1.4's own layout
/// modules, called read-only; `free` and `mosaic` are this module's.
pub fn modes_layout(
    mode: GridMode,
    ids: &[String],
    shapes: &BTreeMap<String, f64>,
    width: f64,
    height: f64,
    rows: usize,
    cols: usize,
) -> ModeLayout {
    let (width_cells, height_cells) = (width.max(1.0) as u32, height.max(1.0) as u32);
    match mode {
        GridMode::AutoRows | GridMode::AutoCols => {
            let flow_mode = if mode == GridMode::AutoCols {
                FlowMode::Cols
            } else {
                FlowMode::Rows
            };
            let mut flow = FlowLayout::with_ids(flow_mode, ids.to_vec());
            flow.fit_to(width_cells, height_cells, shapes);
            ModeLayout::new(mode, flow.boxes(&Weights::even()))
        }
        GridMode::AutoShapes => {
            let mut flow = FlowLayout::with_ids(FlowMode::Shapes, ids.to_vec());
            flow.is_match_shapes = true;
            flow.fit_to(width_cells, height_cells, shapes);
            ModeLayout::new(mode, flow.boxes(&Weights::even()))
        }
        GridMode::Fixed => {
            let mut grid = GridLayout::new(rows.max(1), cols.max(1), false, Vec::new());
            grid.add(ids);
            let boxes = grid
                .boxes(&Weights::even())
                .into_iter()
                .map(|(cell, b)| (cell.video_id, b))
                .collect();
            ModeLayout::new(mode, boxes)
        }
        GridMode::Free | GridMode::Mosaic => {
            let mut session = FreeLayoutSession::new(mode, width, height);
            session.shapes = shapes.clone();
            session.set_videos(ids);
            if mode == GridMode::Mosaic {
                session.arrange();
            }
            ModeLayout::new(mode, session.boxes(width, height))
        }
    }
}

/// What a Mosaic drag runs on: the hero tile and the locked tiles, and the
/// two flags upstream's `tile_drag_of` fixes for it.
#[derive(Debug, Clone)]
pub struct MosaicDrag {
    /// The tiles a drag sees: the hero and the locked ones, in stacking order.
    pub tiles: FreeTiles,
    /// Whether it may go over them (true: the others make room).
    pub is_over: bool,
    /// Whether it pushes them (false: Mosaic arranges instead).
    pub is_pushing: bool,
}

/// The tiles a Mosaic drag sees, from all the tiles and the locked ids
/// (upstream `tile_drag_of`'s filter, `player/managers/free_tiles.py`
/// lines 287-294): the hero and the locked tiles, keeping their stacking
/// order.
pub fn mosaic_drag_tiles(tiles: &FreeTiles, hero: &str, locked_ids: &[String]) -> FreeTiles {
    let mut filtered = tiles.copy();
    filtered.tiles = tiles
        .tiles
        .iter()
        .filter(|(id, _)| id == hero || locked_ids.contains(id))
        .cloned()
        .collect();
    filtered
}

/// Mosaic's drag parameters for a hero tile (upstream `tile_drag_of`).
pub fn mosaic_drag(
    tiles: &FreeTiles,
    hero: &str,
    locked_ids: &[String],
    handle: Handle,
    page_width: f64,
    page_height: f64,
    pointer: (f64, f64),
    shape: f64,
    snaps: &[TileSnap],
) -> Option<(MosaicDrag, TileDrag)> {
    let filtered = mosaic_drag_tiles(tiles, hero, locked_ids);
    let drag = TileDrag::new(
        &filtered,
        hero,
        handle,
        page_width,
        page_height,
        pointer,
        Some(shape),
        snaps,
        true,
        false,
    )?;
    Some((
        MosaicDrag {
            tiles: filtered,
            is_over: true,
            is_pushing: false,
        },
        drag,
    ))
}

/// The drag a pointer makes in Free Tiles: over the others or pushing them,
/// as the tile overlap setting says (`tile_drag_of`).
#[allow(clippy::too_many_arguments)]
pub fn free_drag(
    tiles: &FreeTiles,
    video_id: &str,
    handle: Handle,
    page_width: f64,
    page_height: f64,
    pointer: (f64, f64),
    shape: Option<f64>,
    snaps: &[TileSnap],
    overlap: TileOverlap,
) -> Option<TileDrag> {
    TileDrag::new(
        tiles,
        video_id,
        handle,
        page_width,
        page_height,
        pointer,
        shape,
        snaps,
        overlap == TileOverlap::On,
        overlap == TileOverlap::Push,
    )
}

/// One Free Tiles or Mosaic layout's whole state.
#[derive(Debug, Clone)]
pub struct FreeLayoutSession {
    /// The tiles.
    pub free: FreeTiles,
    /// Which of the modes this layout is in.
    pub mode: GridMode,
    /// How much of a tile is cropped, in percent.
    pub tile_crop: i64,
    /// Whether Arrange reorders the videos to fit.
    pub is_reordered: bool,
    /// Each video's shape.
    pub shapes: BTreeMap<String, f64>,
    /// The area the tiles are shown in.
    pub area: (f64, f64),
    /// What Arrange keeps between calls.
    pub cache: ArrangeCache,
    /// How much each locked tile gave, the last time (Mosaic).
    pub gives: Vec<(String, f64)>,
    /// The drag under way, if any.
    pub drag: Option<TileDrag>,
    /// The tiles as they were when the drag began, for Undo and Cancel.
    pub drag_before: Option<FreeTiles>,
    /// In Fit Shapes, how many steps bigger each video's tile is made.
    pub sizes: BTreeMap<String, i64>,
    /// What Undo goes back to, oldest first.
    pub undo: Vec<UndoState>,
}

/// What Undo goes back to: the tiles (with their locks, homes and page) and
/// the Fit Shapes size steps, as they were before one change.
#[derive(Debug, Clone)]
pub struct UndoState {
    /// The page and its tiles.
    pub free: FreeTiles,
    /// The size steps, by video.
    pub sizes: BTreeMap<String, i64>,
}

/// How many Undo steps are kept (upstream `UNDO_LIMIT`, `grid.py:71`).
pub const UNDO_LIMIT: usize = 50;

impl FreeLayoutSession {
    /// An empty layout of this mode in an area of this size.
    pub fn new(mode: GridMode, width: f64, height: f64) -> Self {
        let mut free = FreeTiles::default();
        free.page_shape = width / height;
        free.page_height = Some(height);
        Self {
            free,
            mode,
            tile_crop: 0,
            is_reordered: false,
            shapes: BTreeMap::new(),
            area: (width, height),
            undo: Vec::new(),
            cache: ArrangeCache::default(),
            gives: Vec::new(),
            drag: None,
            drag_before: None,
            sizes: BTreeMap::new(),
        }
    }

    /// The videos put on a page the area's size, where the Auto layout has
    /// them (upstream `_make_free`: nothing moves until it is moved by hand).
    pub fn set_videos(&mut self, ids: &[String]) {
        let (width, height) = self.area;
        let layout = modes_layout(
            GridMode::AutoRows,
            ids,
            &self.shapes,
            width,
            height,
            3,
            3,
        );
        self.free.tiles = layout.boxes;
        self.free.set_page(width, height);
    }

    /// An area of this size now.
    pub fn set_area(&mut self, width: f64, height: f64) {
        let before = self.mark();
        self.area = (width, height);
        self.free.resized_to(width, height);
        if before.free.page_height != self.free.page_height || self.mode == GridMode::Mosaic {
            self.remember(before);
        }
    }

    /// Every tile's box, as shares of an area of this size.
    pub fn boxes(&self, width: f64, height: f64) -> Vec<(String, Box)> {
        self.free.boxes(width, height)
    }

    /// Every tile's rect, on a page of the area's size.
    pub fn rects(&self) -> Vec<(String, Rect)> {
        self.free.rects(self.area.0, self.area.1)
    }

    /// Where a locked tile goes in an area of this size (Mosaic keeps them
    /// where they were put).
    pub fn home_rects(&self, width: f64, height: f64) -> Vec<(String, Rect)> {
        self.free.home_rects(&self.free.locked.clone(), width, height)
    }

    /// The videos a Mosaic arranges around: the locked ones, not counting one
    /// held by the pointer.
    fn locked_ids(&self) -> Vec<String> {
        let held = self.drag.as_ref().map(|drag| drag.video_id.clone());
        self.free
            .locked
            .iter()
            .filter(|id| Some(*id) != held.as_ref())
            .cloned()
            .collect()
    }

    /// What arranging takes: the videos but the walls, where they are read,
    /// their shapes and the crop limit (upstream `_to_arrange`).
    fn to_arrange(
        &self,
        walls: &[String],
        rects: &[(String, Rect)],
    ) -> (Vec<String>, Vec<(String, Rect)>, BTreeMap<String, f64>, i64) {
        let ids: Vec<String> = self
            .free
            .tiles
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| !walls.contains(id))
            .collect();
        let at: Vec<(String, Rect)> = rects.to_vec();
        let shapes: BTreeMap<String, f64> = ids
            .iter()
            .map(|id| (id.clone(), self.shape_of(id)))
            .collect();
        (ids, at, shapes, self.tile_crop)
    }

    /// A video's shape, or the default.
    pub fn shape_of(&self, video_id: &str) -> f64 {
        self.shapes
            .get(video_id)
            .copied()
            .unwrap_or(DEFAULT_SHAPE)
    }

    /// The tiles laid out anew around those locked (upstream `_arranged`).
    pub fn arranged(&mut self) -> Option<Vec<(String, Box)>> {
        let (width, height) = self.area;
        self.free.fill(width, height);

        let mut rects = self.free.rects(width, height);
        if self.mode == GridMode::Mosaic {
            for (video_id, rect) in self.free.home_rects(&self.free.locked.clone(), width, height) {
                if let Some(entry) = rects.iter_mut().find(|(id, _)| id == &video_id) {
                    entry.1 = rect;
                }
            }
        }

        let locked = self.locked_ids();
        let walls: Vec<(String, Rect)> = rects
            .iter()
            .filter(|(id, _)| locked.contains(id))
            .cloned()
            .collect();
        let fallbacks: Vec<Vec<(String, Rect)>> = vec![walls.clone(), Vec::new()];
        for walls in fallbacks {
            let wall_ids: Vec<String> = walls.iter().map(|(id, _)| id.clone()).collect();
            let boxes = if self.mode == GridMode::Mosaic && !walls.is_empty() {
                self.arranged_giving(&walls, &rects, width, height)
            } else {
                let (ids, at, shapes, crop) = self.to_arrange(&wall_ids, &rects);
                let walls_rects: Vec<Rect> = walls.iter().map(|(_, rect)| *rect).collect();
                let found = arrange_around(
                    width,
                    height,
                    &walls_rects,
                    &ids,
                    &at,
                    &shapes,
                    crop,
                    self.is_reordered,
                    Some(&mut self.cache),
                );
                found.map(|boxes| {
                    let mut merged = boxes;
                    for (video_id, rect) in &walls {
                        merged.push((video_id.clone(), rect.as_box(width, height)));
                    }
                    merged
                })
            };
            if let Some(boxes) = boxes {
                return Some(boxes);
            }
        }
        None
    }

    /// Mosaic: the others arranged around the locked tiles, each made a little
    /// bigger or smaller where that closes a gap (upstream
    /// `_arranged_giving`).
    fn arranged_giving(
        &mut self,
        walls: &[(String, Rect)],
        rects: &[(String, Rect)],
        width: f64,
        height: f64,
    ) -> Option<Vec<(String, Box)>> {
        let wall_ids: Vec<String> = walls.iter().map(|(id, _)| id.clone()).collect();
        let (ids, at, shapes, crop) = self.to_arrange(&wall_ids, rects);
        let gives = self.gives.clone();
        let found = arrange_giving(
            width,
            height,
            walls,
            &ids,
            &at,
            &shapes,
            crop,
            self.is_reordered,
            Some(&mut self.cache),
            Some(&gives),
            false,
        );
        let (boxes, given, scales) = found?;
        self.gives = scales
            .iter()
            .map(|(video_id, scale)| {
                let home = self
                    .free
                    .homes
                    .iter()
                    .find(|(id, _)| id == video_id)
                    .map(|(_, home)| *home);
                (video_id.clone(), home.map_or(*scale, |_| *scale))
            })
            .collect();
        let mut merged = boxes;
        for (video_id, rect) in given {
            merged.push((video_id, rect.as_box(width, height)));
        }
        Some(merged)
    }

    /// Arrange: the tiles not locked laid out anew around those that are.
    pub fn arrange(&mut self) -> bool {
        let before = self.mark();
        let Some(boxes) = self.arranged() else {
            return false;
        };
        self.free.arrange(&boxes);
        self.remember(before);
        true
    }

    /// A tile locked, and put in front of the others, or let go of.
    pub fn set_locked(&mut self, video_id: &str, is_locked: bool) {
        let before = self.mark();
        self.free.set_locked(video_id, is_locked);
        self.remember(before);
    }

    /// Every tile let go of.
    pub fn unlock_all(&mut self) {
        let before = self.mark();
        self.free.unlock_all();
        self.remember(before);
    }

    /// A tile moved to a rect on the page as it is.
    pub fn set_rect(&mut self, video_id: &str, rect: Rect) {
        let before = self.mark();
        let (width, height) = self.area;
        self.free.set_rect(video_id, rect, width, height);
        self.remember(before);
    }

    /// The mode switched. A drag under way is cancelled first: it moved the
    /// old mode's page, and its drop must never land on the new one.
    ///
    /// Upstream's mode command rebuilds the page instead of switching under a
    /// drag; cancelling is this port's equivalent, and leaves the tiles where
    /// the drag began.
    pub fn set_mode(&mut self, mode: GridMode) {
        if self.mode == mode {
            return;
        }
        self.cancel_drag();
        self.mode = mode;
    }

    /// A tile made a step bigger (`way` 1) or smaller (`way` -1) in Fit
    /// Shapes: the size step the `.gpls` file keeps, chosen by upstream's
    /// search (the nearest that changes the tile's size). `None` where the
    /// step is unavailable (not Fit Shapes, no such video, no room, or no
    /// gain): nothing changes then, and Undo keeps nothing.
    pub fn step_cell_size(&mut self, video_id: &str, way: i64) -> Option<i64> {
        let size = self.size_step_for(video_id, way)?;
        let before = self.mark();
        let mut sizes = self.sized_sizes();
        sizes.remove(video_id);
        if size != 0 {
            sizes.insert(video_id.to_owned(), size);
        }
        self.sizes = sizes;
        self.remember(before);
        Some(size)
    }

    /// The size a step would make a video's tile, without changing anything:
    /// `None` where the step is unavailable.
    pub fn size_step_for(&self, video_id: &str, way: i64) -> Option<i64> {
        if self.mode != GridMode::AutoShapes {
            return None;
        }
        if !self.free.contains(video_id) {
            return None;
        }
        self.shapes_fitter().size_step(video_id, way)
    }

    /// Whether a step is available at all (upstream `is_grid_cell_steppable`:
    /// in Fit Shapes, whether a step changes the tile).
    pub fn can_step_cell_size(&self, video_id: &str, way: i64) -> bool {
        self.size_step_for(video_id, way).is_some()
    }

    /// The videos made bigger or smaller, and on the page: what the file
    /// keeps (upstream `FlowLayout.sized`).
    pub fn sized_sizes(&self) -> BTreeMap<String, i64> {
        sized(&self.sizes, &self.video_ids())
    }

    /// The videos on the page, in stacking order.
    fn video_ids(&self) -> Vec<String> {
        self.free.tiles.iter().map(|(id, _)| id.clone()).collect()
    }

    /// Fit Shapes over the page: the real worth of each video's size step,
    /// handed to P1.4's justified split search (`crate::layout` untouched).
    pub fn shapes_fitter(&self) -> ShapesFitter {
        let (width, height) = self.area;
        let mut fitter = ShapesFitter::new(
            &self.video_ids(),
            &self.shapes,
            width,
            height,
            self.tile_crop,
            self.is_reordered,
            &self.sizes,
        );
        fitter.fit();
        fitter
    }

    /// What a video's tile looks like in Fit Shapes, as shares of the area:
    /// its size step makes it bigger or smaller, and changing a step moves
    /// the lines.
    pub fn shapes_boxes(&self, width: f64, height: f64) -> Vec<(String, Box)> {
        let mut fitter = ShapesFitter::new(
            &self.video_ids(),
            &self.shapes,
            width,
            height,
            self.tile_crop,
            self.is_reordered,
            &self.sizes,
        );
        fitter.fit();
        fitter.boxes()
    }

    /// The drag under way, begun from these inputs. The state at the press is
    /// kept, so Cancel goes back to it and Undo sees the whole drag as one
    /// change.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_drag(
        &mut self,
        video_id: &str,
        handle: Handle,
        pointer: (f64, f64),
        snaps: &[TileSnap],
        overlap: TileOverlap,
    ) -> bool {
        let (width, height) = self.area;
        if self.mode == GridMode::Mosaic {
            let locked = self.free.locked.clone();
            let mut tiles = self.free.copy();
            tiles.tiles = self
                .free
                .tiles
                .iter()
                .filter(|(id, _)| id == video_id || locked.contains(id))
                .cloned()
                .collect();
            let Some(drag) = TileDrag::new(
                &tiles,
                video_id,
                handle,
                width,
                height,
                pointer,
                Some(self.shape_of(video_id)),
                snaps,
                true,
                false,
            ) else {
                return false;
            };
            self.drag_before = Some(self.free.clone());
            self.drag = Some(drag);
            return true;
        }

        let Some(drag) = free_drag(
            &self.free,
            video_id,
            handle,
            width,
            height,
            pointer,
            Some(self.shape_of(video_id)),
            snaps,
            overlap,
        ) else {
            return false;
        };
        self.drag_before = Some(self.free.clone());
        self.drag = Some(drag);
        true
    }

    /// The drag's tile where the pointer takes it, and what it is in line
    /// with. The absolute pointer is passed every time: no delta is
    /// accumulated, so there is no drift.
    pub fn update_drag(
        &mut self,
        pointer: (f64, f64),
        is_snapping: bool,
        keeps_shape: bool,
    ) -> Option<Rect> {
        let drag = self.drag.as_mut()?;
        Some(drag.moved(pointer, is_snapping, keeps_shape))
    }

    /// What the drag is in line with, to draw while it is held.
    pub fn drag_guides(&mut self) -> Vec<super::types::Guide> {
        match self.drag.as_mut() {
            Some(drag) => drag.guides(),
            None => Vec::new(),
        }
    }

    /// The tiles a drag has pushed aside, where they are now.
    pub fn drag_pushed(&self) -> Vec<(String, Rect)> {
        self.drag
            .as_ref()
            .map(|drag| {
                drag.pushed
                    .iter()
                    .filter(|(id, rect)| {
                        drag.others_now()
                            .iter()
                            .find(|(other, _)| other == id)
                            .is_some_and(|(_, spot)| rect != spot)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The drag let go of: the tile, and the others it pushed, stay where the
    /// drag has them; in Mosaic the rest are arranged around it.
    pub fn end_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let before = self.drag_before.take().unwrap_or_else(|| self.free.clone());
        let (width, height) = self.area;
        let rect = drag.rect;
        if self.free.contains(&drag.video_id) {
            self.free.set_rect(&drag.video_id, rect, width, height);
            for (video_id, pushed) in &drag.pushed {
                if self.free.contains(video_id) {
                    self.free.set_rect(video_id, *pushed, width, height);
                }
            }
        }
        let undo = UndoState {
            free: before,
            sizes: self.sizes.clone(),
        };
        self.remember(undo);
        if self.mode == GridMode::Mosaic {
            self.arrange();
        }
        true
    }

    /// The drag put back where it started (upstream `cancel_grid_change`).
    pub fn cancel_drag(&mut self) -> bool {
        self.drag = None;
        match self.drag_before.take() {
            Some(before) => {
                self.free = before;
                true
            }
            None => false,
        }
    }

    /// The layout put back as it was before the last remembered change.
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(before) => {
                self.free = before.free;
                self.sizes = before.sizes;
                true
            }
            None => false,
        }
    }

    /// The state as it is now, for Undo to come back to.
    fn mark(&self) -> UndoState {
        UndoState {
            free: self.free.clone(),
            sizes: self.sizes.clone(),
        }
    }

    /// A layout snapshot remembered, for Undo, if it is a change.
    fn remember(&mut self, before: UndoState) {
        if same_layout(&before.free, &self.free) && before.sizes == self.sizes {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > UNDO_LIMIT {
            let excess = self.undo.len() - UNDO_LIMIT;
            self.undo.drain(0..excess);
        }
    }

    // --- the `.gpls` `GridState` ---

    /// The grid as the playlist file keeps it (upstream `grid_state`,
    /// `grid.py` lines 436-465).
    pub fn grid_state(&self) -> GridState {
        let tiles: Vec<GridTile> = self
            .free
            .tiles
            .iter()
            .map(|(video_id, b)| GridTile {
                video_id: video_id.clone(),
                box_shape: vec![b.left, b.top, b.right, b.bottom],
                extra: Extra::new(),
            })
            .collect();
        let has_tiles = !tiles.is_empty();
        let locked_tiles: Vec<String> = self
            .free
            .tiles
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| self.free.is_locked(id))
            .collect();
        let locked_homes: Vec<LockedHome> = self
            .free
            .homes
            .iter()
            .filter(|(id, _)| self.free.contains(id) && self.free.is_locked(id))
            .map(|(video_id, (b, page_width, page_height))| LockedHome {
                video_id: video_id.clone(),
                box_shape: vec![b.left, b.top, b.right, b.bottom],
                page: vec![*page_width, *page_height],
                extra: Extra::new(),
            })
            .collect();

        GridState {
            mode: Some(self.mode),
            tile_resize: Some(self.free.resize),
            tiles,
            page_shape: has_tiles.then_some(self.free.page_shape),
            page_height: if has_tiles { self.free.page_height } else { None },
            is_tiles_as_placed: self.free.is_as_placed,
            locked_tiles,
            locked_homes,
            // Upstream writes `sizes=self._flow.sized()` (`grid.py:443`):
            // nonzero steps of videos the layout holds only.
            sizes: self.sized_sizes(),
            is_reordered: Some(self.is_reordered),
            tile_crop: Some(self.tile_crop),
            ..GridState::default()
        }
    }

    /// The grid as a playlist or a snapshot has it (upstream
    /// `_load_grid_state`, `grid.py` lines 468-535).
    pub fn load_grid_state(&mut self, state: &GridState) {
        if let Some(mode) = state.mode {
            self.mode = mode;
        }
        self.free.tiles = state
            .tiles
            .iter()
            .filter(|tile| tile.box_shape.len() == 4)
            .map(|tile| {
                let b = &tile.box_shape;
                (tile.video_id.clone(), Box::new(b[0], b[1], b[2], b[3]))
            })
            .collect();
        self.free.locked = state
            .locked_tiles
            .iter()
            .filter(|id| self.free.contains(id))
            .cloned()
            .collect();
        if let Some(page_shape) = state.page_shape {
            if page_shape != 0.0 {
                self.free.page_shape = page_shape;
            }
        }
        self.free.page_height = state.page_height;
        self.free.homes = state
            .locked_homes
            .iter()
            .filter(|home| {
                self.free.is_locked(&home.video_id)
                    && home.box_shape.len() == 4
                    && home.page.len() == 2
                    && home.page.iter().copied().fold(f64::INFINITY, f64::min) > 0.0
            })
            .map(|home| {
                let b = &home.box_shape;
                (
                    home.video_id.clone(),
                    (
                        Box::new(b[0], b[1], b[2], b[3]),
                        home.page[0],
                        home.page[1],
                    ),
                )
            })
            .collect();
        let orphaned: Vec<String> = self
            .free
            .locked
            .iter()
            .filter(|id| !self.free.homes.iter().any(|(home_id, _)| home_id == *id))
            .cloned()
            .collect();
        for video_id in orphaned {
            self.free.set_home_here(&video_id);
        }
        self.free.resize = state.tile_resize.unwrap_or(TileResize::Fit);
        self.free.is_as_placed = state.is_tiles_as_placed;
        if let Some(crop) = state.tile_crop {
            self.tile_crop = crop;
        }
        if let Some(is_reordered) = state.is_reordered {
            self.is_reordered = is_reordered;
        }
        self.sizes = state.sizes.clone();
    }

    /// The locked tile holding a rect, for the tests and Mosaic's filter.
    pub fn locked_rect(&self, video_id: &str) -> Option<Rect> {
        get_rect(&self.rects(), video_id).filter(|_| self.free.is_locked(video_id))
    }
}

/// Whether two layouts are the same state, for Undo's "a change was made".
fn same_layout(a: &FreeTiles, b: &FreeTiles) -> bool {
    a.tiles == b.tiles
        && a.locked == b.locked
        && a.homes.len() == b.homes.len()
        && a.homes.iter().all(|(id, home)| {
            b.homes
                .iter()
                .find(|(other, _)| other == id)
                .is_some_and(|(_, other)| other == home)
        })
        && a.page_shape == b.page_shape
        && a.page_height == b.page_height
        && a.resize == b.resize
        && a.is_as_placed == b.is_as_placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freetiles::types::MOVE;

    fn boxes_at(width: f64, height: f64) -> FreeLayoutSession {
        let mut session = FreeLayoutSession::new(GridMode::Free, width, height);
        session.set_videos(&["a".to_owned(), "b".to_owned(), "c".to_owned()]);
        session
    }

    #[test]
    fn every_mode_has_a_real_layout() {
        let ids: Vec<String> = (0..4).map(|at| format!("v{at}")).collect();
        let shapes: BTreeMap<String, f64> = ids
            .iter()
            .map(|id| (id.clone(), if id.ends_with('1') { 4.0 / 3.0 } else { 16.0 / 9.0 }))
            .collect();
        for mode in GridMode::ALL {
            let layout = modes_layout(*mode, &ids, &shapes, 1280.0, 720.0, 3, 3);
            assert_eq!(layout.mode, mode.as_str());
            assert!(!layout.is_fallback);
            assert!(layout.notice.is_none());
            assert_eq!(layout.boxes.len(), ids.len(), "mode {}", mode.as_str());
            for (_, b) in &layout.boxes {
                assert!(b.left.is_finite() && b.right.is_finite());
                assert!(b.right > b.left && b.bottom > b.top);
            }
        }
    }

    #[test]
    fn a_free_layout_keeps_its_tiles_on_the_page() {
        let session = boxes_at(1280.0, 720.0);
        let boxes = session.boxes(1280.0, 720.0);
        assert_eq!(boxes.len(), 3);
        for (_, b) in boxes {
            assert!(b.left >= -1e-9 && b.top >= -1e-9);
            assert!(b.right <= 1.0 + 1e-9 && b.bottom <= 1.0 + 1e-9);
        }
    }

    #[test]
    fn a_locked_tile_keeps_its_home_across_a_resize() {
        let mut session = boxes_at(1280.0, 720.0);
        session.free.fill(1280.0, 720.0);
        session.set_locked("a", true);
        let home = session.rects().iter().find(|(id, _)| id == "a").map(|(_, r)| *r);
        session.set_area(900.0, 1200.0);
        let at = session
            .home_rects(900.0, 1200.0)
            .into_iter()
            .find(|(id, _)| id == "a")
            .map(|(_, r)| r);
        assert!(home.is_some());
        assert!(at.is_some());
        assert!(at.unwrap().is_inside(Rect::page(900.0, 1200.0)));
    }

    #[test]
    fn undo_goes_back_through_a_lock_and_a_move() {
        let mut session = boxes_at(1280.0, 720.0);
        session.free.fill(1280.0, 720.0);
        let start = session.free.tiles.clone();
        session.set_locked("a", true);
        assert!(session.undo());
        assert_eq!(session.free.tiles, start);
    }

    #[test]
    fn the_grid_state_round_trips_through_the_session() {
        let mut session = boxes_at(1280.0, 720.0);
        session.set_mode(GridMode::AutoShapes);
        assert_eq!(
            session.step_cell_size("c", 1),
            Some(1),
            "the nearest step that makes the tile bigger"
        );
        session.free.fill(1280.0, 720.0);
        session.set_locked("b", true);
        let state = session.grid_state();
        assert_eq!(state.tiles.len(), 3);
        assert_eq!(state.locked_tiles, vec!["b".to_owned()]);
        assert_eq!(state.locked_homes.len(), 1);
        assert_eq!(state.sizes.get("c"), Some(&1));

        let mut other = FreeLayoutSession::new(GridMode::Free, 1280.0, 720.0);
        other.load_grid_state(&state);
        let again = other.grid_state();
        assert_eq!(again.tiles, state.tiles);
        assert_eq!(again.locked_tiles, state.locked_tiles);
        assert_eq!(again.locked_homes, state.locked_homes);
        assert_eq!(again.sizes, state.sizes);
        assert_eq!(again.page_shape, state.page_shape);
        assert_eq!(again.page_height, state.page_height);
        assert!(again.is_tiles_as_placed);
    }

    #[test]
    fn a_size_step_is_searched_and_undo_brings_the_sizes_back() {
        let mut session = boxes_at(1280.0, 720.0);
        session.set_mode(GridMode::AutoShapes);
        assert_eq!(session.step_cell_size("c", 1), Some(1));
        assert_eq!(session.sizes.get("c"), Some(&1));
        let with_size = session.shapes_boxes(1280.0, 720.0);
        assert_eq!(with_size.len(), 3);
        // Upstream's search, not a raw increment: the step is the nearest size
        // that really changes the tile.
        assert!(session.undo());
        assert_eq!(session.sizes.get("c"), None, "Undo takes the step back");
    }

    #[test]
    fn a_step_is_unavailable_outside_fit_shapes_and_changes_nothing() {
        let mut session = boxes_at(1280.0, 720.0);
        let undo_before = session.undo.len();
        assert_eq!(session.step_cell_size("a", 1), None, "Free Tiles has no sizes");
        assert!(!session.can_step_cell_size("a", 1));
        assert!(session.sizes.is_empty());
        assert_eq!(session.undo.len(), undo_before, "nothing was remembered");

        session.set_mode(GridMode::AutoShapes);
        assert_eq!(session.step_cell_size("gone", 1), None, "no such video");
        assert!(!session.can_step_cell_size("a", 2), "a step is one way only");
        assert!(session.sizes.is_empty());
    }

    #[test]
    fn the_saved_sizes_are_the_nonzero_steps_of_videos_on_the_page() {
        let mut session = boxes_at(1280.0, 720.0);
        session.set_mode(GridMode::AutoShapes);
        session.sizes.insert("a".to_owned(), 2);
        session.sizes.insert("b".to_owned(), 0);
        session.sizes.insert("gone".to_owned(), -4);
        let state = session.grid_state();
        assert_eq!(state.sizes, BTreeMap::from([("a".to_owned(), 2)]));

        let mut other = FreeLayoutSession::new(GridMode::AutoShapes, 1280.0, 720.0);
        other.load_grid_state(&state);
        assert_eq!(other.grid_state().sizes, state.sizes);
    }

    #[test]
    fn undo_keeps_fifty_changes_and_no_more() {
        let mut session = boxes_at(1280.0, 720.0);
        session.free.fill(1280.0, 720.0);
        for at in 0..55 {
            session.set_locked("a", at % 2 == 0);
        }
        assert_eq!(session.undo.len(), UNDO_LIMIT);
        assert_eq!(UNDO_LIMIT, 50, "upstream `UNDO_LIMIT`, grid.py:71");
    }

    #[test]
    fn switching_mode_cancels_the_drag_under_way() {
        let mut session = boxes_at(1280.0, 720.0);
        session.free.fill(1280.0, 720.0);
        let before = session.free.tiles.clone();
        let press = (100.0, 100.0);
        assert!(session.begin_drag(
            "a",
            MOVE,
            press,
            &crate::playlist::enums::TileSnap::ALL,
            crate::playlist::enums::TileOverlap::Off,
        ));
        assert!(session.update_drag((200.0, 120.0), true, true).is_some());
        assert!(session.drag.is_some());

        session.set_mode(GridMode::Mosaic);
        assert!(session.drag.is_none(), "the drag was cancelled");
        assert!(session.drag_before.is_none());
        assert_eq!(session.free.tiles, before, "the tile is where it was");
        assert!(!session.end_drag(), "a drop now lands nowhere");
    }
}
