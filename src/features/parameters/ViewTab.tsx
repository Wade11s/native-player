// The Parameters window's View tab (P2.3, issue #18).
//
// Presentation only: every control calls the View & Playback controller, which
// asks the Rust planner for the value and the commands. Placement (mode, shape,
// crop, anchor, shift, scale, turn) goes to the renderer's `ViewSink`; the
// picture's adjustments and the deinterlacing go to mpv as the one `vf` chain
// (ADR `0014`). Mirrors upstream `dialogs/video_parameters_view.py`'s cards —
// view, turn, crop, zoom, position, adjustments, effects — with `src/ui`
// controls and semantic theme tokens only.

import { signal, Text, View, type Accessor } from "nsh";
import { Button, Field, Select, Slider, Switch } from "../../ui";
import { CropRatioDialog } from "./CropRatioDialog";
import { PARAMETERS_LABELS as L } from "./labels";
import type {
  PictureField,
  ViewPlaybackCatalog,
  ViewPlaybackSnapshot,
  ViewPlaybackViewState,
  ViewParamsWire,
} from "./types";
import type { ViewPlaybackController } from "./viewPlaybackController";

/** The card heading: every section of the tab starts with one. */
function Heading(props: { children: string }) {
  return (
    <Text role="header" class="text-sm font-semibold text-foreground">
      {props.children}
    </Text>
  );
}

/** The 3 × 3 anchor grid's reading order, top row first. */
const ANCHOR_ROWS: string[][] = [
  ["top_left", "top", "top_right"],
  ["left", "center", "right"],
  ["bottom_left", "bottom", "bottom_right"],
];

/** A slider row for one picture value. */
function PictureSlider(props: {
  controller: ViewPlaybackController;
  field: PictureField;
  value: number;
}) {
  return (
    <View class="gap-1">
      <Text class="text-xs text-muted-foreground">
        {`${props.field.label}: ${props.controller.signed(props.value)}`}
      </Text>
      <Slider
        value={props.value}
        min={props.field.min}
        max={props.field.max}
        step={1}
        accessibilityLabel={props.field.label}
        testID={`view-picture-${props.field.field}`}
        onChange={({ value }) => {
          if (typeof value === "number") {
            props.controller.setPictureField(props.field.field, value);
          }
        }}
      />
    </View>
  );
}

/** The View tab. */
export function ViewTab(props: {
  controller: ViewPlaybackController;
  view: Accessor<ViewPlaybackViewState>;
}) {
  const snapshot = (): ViewPlaybackSnapshot | null => props.view().snapshot;
  const catalog = (): ViewPlaybackCatalog | null => props.view().catalog;
  const viewOf = (): ViewParamsWire | null => snapshot()?.view ?? null;

  // Local drafts for the typed fields; the model is the source of truth for
  // every committed value (a draft is only what has been typed).
  const aspectDraft = signal("");
  const aspectError = signal<string | null>(null);
  const marginDrafts = signal<[string, string, string, string]>(["0", "0", "0", "0"]);
  const shiftDraft = signal<[string, string]>(["0", "0"]);
  const dialogOpen = signal(false);

  const optionsOf = (choices: { value: string; label: string }[] | undefined) =>
    (choices ?? []).map((choice) => ({ value: choice.value, title: choice.label }));

  const cropItems = () => {
    const presets = catalog()?.crop_presets ?? [];
    return [
      { value: "custom", title: "Custom margins" },
      { value: "none", title: L.view.cropNone },
      ...presets.map((ratio) => ({ value: ratio, title: ratio })),
    ];
  };

  const cropSelectValue = (): string => {
    const ratio = viewOf()?.crop_ratio ?? "";
    if (ratio === "") return "custom";
    if (ratio === (catalog()?.constants.no_crop_ratio ?? "none")) return "none";
    return ratio;
  };

  const commitMargins = (patch: Record<number, number>) => {
    const current = viewOf()?.crop ?? ([0, 0, 0, 0] as [number, number, number, number]);
    const next: [number, number, number, number] = [
      patch[0] ?? current[0],
      patch[1] ?? current[1],
      patch[2] ?? current[2],
      patch[3] ?? current[3],
    ];
    marginDrafts.set(next.map(String) as [string, string, string, string]);
    props.controller.setCropMargins(next);
  };

  const commitDraftMargins = () => {
    const values = marginDrafts().map((text) => {
      const parsed = Number.parseInt(text, 10);
      return Number.isFinite(parsed) ? parsed : 0;
    });
    props.controller.setCropMargins(values as [number, number, number, number]);
  };

  const commitShift = (patch: Record<number, number>) => {
    const current = viewOf()?.shift ?? ([0, 0] as [number, number]);
    const next: [number, number] = [patch[0] ?? current[0], patch[1] ?? current[1]];
    shiftDraft.set(next.map(String) as [string, string]);
    props.controller.setShift(next[0], next[1]);
  };

  const commitDraftShift = () => {
    const values = shiftDraft().map((text) => {
      const parsed = Number.parseInt(text, 10);
      return Number.isFinite(parsed) ? parsed : 0;
    });
    props.controller.setShift(values[0], values[1]);
  };

  const unavailableModes = (): string[] => snapshot()?.unavailable.deinterlace_modes ?? [];
  const deinterlaceItems = () =>
    (catalog()?.deinterlace_modes ?? []).map((choice) => ({
      value: choice.value,
      title: choice.label,
      disabled: unavailableModes().includes(choice.value),
    }));

  const pictureValue = (field: PictureField): number => {
    const picture = snapshot()?.picture;
    if (picture === null || picture === undefined) return 0;
    const value = (picture as unknown as Record<string, number>)[field.field];
    return typeof value === "number" ? value : 0;
  };

  const effectOn = (field: string): boolean => {
    const picture = snapshot()?.picture;
    if (picture === null || picture === undefined) return false;
    return (picture as unknown as Record<string, boolean>)[field] === true;
  };

  return (
    <View class="flex-1 gap-5 p-4">
      <If when={!props.view().available}>
        <Text testID="view-unavailable" class="text-sm text-muted-foreground">
          {L.viewPlaybackUnavailable}
        </Text>
      </If>

      <Text testID="view-summary" class="text-sm text-foreground">
        {`${viewOf()?.cell_view_mode ?? "fill"} · ${viewOf()?.aspect_ratio || L.view.aspectOwn} · crop ${viewOf()?.crop.join(",") ?? "0,0,0,0"} · ${viewOf()?.crop_ratio || "custom"} · ${viewOf()?.anchor ?? "center"} · zoom ${(viewOf()?.scale ?? 1).toFixed(2)} · ${viewOf()?.transform ?? "none"}`}
      </Text>

      <View class="gap-2">
        <Heading>{L.view.fit}</Heading>
        <View class="flex-row items-center gap-2">
          <Select
            items={optionsOf(catalog()?.view_modes)}
            value={viewOf()?.cell_view_mode ?? null}
            accessibilityLabel={L.view.fit}
            testID="view-view-mode"
            onChange={({ value }) => {
              if (value !== null) props.controller.setViewMode(value);
            }}
          />
          <Select
            items={optionsOf(catalog()?.picture_scalings)}
            value={viewOf()?.picture_scaling ?? null}
            accessibilityLabel={L.view.scaling}
            testID="view-scaling"
            onChange={({ value }) => {
              if (value !== null) props.controller.setPictureScaling(value);
            }}
          />
        </View>
        <View class="flex-row items-end gap-2">
          <Select
            items={[
              { value: "", title: L.view.aspectOwn },
              ...(catalog()?.aspect_presets ?? []).map((ratio) => ({
                value: ratio,
                title: ratio,
              })),
              { value: catalog()?.constants.own_aspect_ratio ?? "own", title: "Own (ignore list)" },
            ]}
            value={viewOf()?.aspect_ratio ?? ""}
            accessibilityLabel={L.view.aspect}
            testID="view-aspect-preset"
            onChange={({ value }) => {
              if (value === null) return;
              aspectDraft.set(value);
              const error = props.controller.setAspectRatio(value);
              aspectError.set(error);
            }}
          />
          <View class="w-40">
            <Field
              label={L.view.aspectCustom}
              value={aspectDraft()}
              error={aspectError()}
              onChange={({ value }) => aspectDraft.set(value)}
              onSubmit={({ text }) => {
                const error = props.controller.setAspectRatio(text);
                aspectError.set(error);
              }}
            />
          </View>
        </View>
        <Button
          testID="view-reset"
          accessibilityLabel={L.view.resetView}
          onPress={() => props.controller.resetView()}
        >
          <Text>{L.view.resetView}</Text>
        </Button>
      </View>

      <View class="gap-2">
        <Heading>{L.view.transform}</Heading>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={optionsOf(catalog()?.transforms)}
            value={viewOf()?.transform ?? null}
            accessibilityLabel={L.view.transform}
            testID="view-transform"
            onChange={({ value }) => {
              if (value !== null) props.controller.setTransform(value);
            }}
          />
          <Button
            testID="view-turn-90"
            accessibilityLabel={L.view.turnClockwise}
            onPress={() => props.controller.turn(90)}
          >
            <Text>90°</Text>
          </Button>
          <Button
            testID="view-turn-180"
            accessibilityLabel={L.view.turnHalf}
            onPress={() => props.controller.turn(180)}
          >
            <Text>180°</Text>
          </Button>
          <Button
            testID="view-turn-270"
            accessibilityLabel={L.view.turnCounter}
            onPress={() => props.controller.turn(270)}
          >
            <Text>270°</Text>
          </Button>
          <Button
            testID="view-flip-across"
            accessibilityLabel={L.view.flipAcross}
            onPress={() => props.controller.flip("across")}
          >
            <Text>{L.view.flipAcross}</Text>
          </Button>
          <Button
            testID="view-flip-up-down"
            accessibilityLabel={L.view.flipUpDown}
            onPress={() => props.controller.flip("up_down")}
          >
            <Text>{L.view.flipUpDown}</Text>
          </Button>
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.view.deinterlace}</Heading>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={optionsOf(catalog()?.deinterlace_states)}
            value={snapshot()?.deinterlace.deinterlace ?? null}
            accessibilityLabel={L.view.deinterlace}
            testID="view-deinterlace"
            onChange={({ value }) => {
              if (value !== null) props.controller.setDeinterlace(value);
            }}
          />
          <Select
            items={deinterlaceItems()}
            value={snapshot()?.deinterlace.deinterlace_mode ?? null}
            accessibilityLabel={L.view.deinterlaceMode}
            testID="view-deinterlace-mode"
            onChange={({ value }) => {
              if (value !== null) props.controller.setDeinterlaceMode(value);
            }}
          />
        </View>
        <Text testID="view-deinterlace-current" class="text-xs text-muted-foreground">
          {`${snapshot()?.deinterlace.deinterlace ?? "auto"} / ${snapshot()?.deinterlace.deinterlace_mode ?? "auto"}`}
        </Text>
        <If when={unavailableModes().length > 0}>
          <Text testID="view-deinterlace-unavailable" class="text-xs text-muted-foreground">
            {`${L.shared.unavailable}: ${unavailableModes().join(", ")}`}
          </Text>
        </If>
        <If when={snapshot()?.deinterlace_options.makes_field_pictures ?? false}>
          <Text testID="view-field-pictures" class="text-xs text-muted-foreground">
            {L.view.fieldPictures}
          </Text>
        </If>
      </View>

      <View class="gap-2">
        <Heading>{L.view.crop}</Heading>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={cropItems()}
            value={cropSelectValue()}
            accessibilityLabel={L.view.cropRatio}
            testID="view-crop-ratio"
            onChange={({ value }) => {
              if (value === null) return;
              if (value === "custom") {
                commitMargins({});
                return;
              }
              if (value === "none") {
                props.controller.clearCrop();
                return;
              }
              props.controller.setCropRatio(value);
            }}
          />
          <Button
            testID="view-crop-dialog"
            accessibilityLabel={L.view.cropDialog}
            onPress={() => dialogOpen.set(true)}
          >
            <Text>{L.view.cropDialog}</Text>
          </Button>
        </View>
        <Each
          of={[
            { key: "left", label: L.view.cropLeft, index: 0 },
            { key: "top", label: L.view.cropTop, index: 1 },
            { key: "right", label: L.view.cropRight, index: 2 },
            { key: "bottom", label: L.view.cropBottom, index: 3 },
          ]}
          key={(row) => row.key}
        >
          {(row) => (
            <View class="flex-row items-end gap-2">
              <View class="w-28">
                <Field
                  label={row().label}
                  value={marginDrafts()[row().index]}
                  onChange={({ value }) => {
                    const drafts = [...marginDrafts()] as [string, string, string, string];
                    drafts[row().index] = value;
                    marginDrafts.set(drafts);
                  }}
                  onSubmit={() => commitDraftMargins()}
                  returnKeyType="done"
                />
              </View>
              <Button
                testID={`view-crop-${row().key}-minus`}
                accessibilityLabel={`${row().label} minus 1`}
                onPress={() =>
                  commitMargins({
                    [row().index]: (viewOf()?.crop[row().index] ?? 0) - 1,
                  })
                }
              >
                <Text>−</Text>
              </Button>
              <Button
                testID={`view-crop-${row().key}-plus`}
                accessibilityLabel={`${row().label} plus 1`}
                onPress={() =>
                  commitMargins({
                    [row().index]: (viewOf()?.crop[row().index] ?? 0) + 1,
                  })
                }
              >
                <Text>+</Text>
              </Button>
            </View>
          )}
        </Each>
        <Button
          testID="view-crop-clear"
          accessibilityLabel={L.view.cropNone}
          onPress={() => props.controller.clearCrop()}
        >
          <Text>{L.view.cropNone}</Text>
        </Button>
      </View>

      <View class="gap-2">
        <Heading>{L.view.zoom}</Heading>
        <Text class="text-xs text-muted-foreground">{`${L.view.zoom}: ${(viewOf()?.scale ?? 1).toFixed(2)}`}</Text>
        <Slider
          value={viewOf()?.scale ?? 1}
          min={catalog()?.constants.min_scale ?? 1}
          max={catalog()?.constants.max_scale ?? 10}
          step={0.01}
          accessibilityLabel={L.view.zoomLevel}
          testID="view-scale"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setScale(value);
          }}
        />
        <View class="flex-row items-center gap-2">
          <Button
            testID="view-zoom-out"
            accessibilityLabel="Zoom out"
            onPress={() => props.controller.stepZoom(-1)}
          >
            <Text>−</Text>
          </Button>
          <Button
            testID="view-zoom-in"
            accessibilityLabel="Zoom in"
            onPress={() => props.controller.stepZoom(1)}
          >
            <Text>+</Text>
          </Button>
          <Button
            testID="view-reset-zoom"
            accessibilityLabel={L.view.zoomReset}
            onPress={() => props.controller.resetZoom()}
          >
            <Text>{L.view.zoomReset}</Text>
          </Button>
        </View>
        <Text class="text-xs text-muted-foreground">
          {`${L.view.zoomStep}: ${snapshot()?.settings.zoom_step ?? 10}${L.view.zoomStepUnit}`}
        </Text>
        <Slider
          value={snapshot()?.settings.zoom_step ?? 10}
          min={1}
          max={100}
          step={1}
          accessibilityLabel={L.view.zoomStep}
          testID="view-zoom-step"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setZoomStep(value);
          }}
        />
        <Switch
          checked={snapshot()?.settings.zoom_proportional ?? false}
          accessibilityLabel={L.view.zoomProportional}
          testID="view-zoom-proportional"
          onChange={({ checked }) => props.controller.setZoomProportional(checked)}
        >
          <Text class="text-sm text-foreground">{L.view.zoomProportional}</Text>
        </Switch>
        <Switch
          checked={viewOf()?.is_zoom_to_cursor ?? false}
          accessibilityLabel={L.view.zoomToCursor}
          testID="view-zoom-to-cursor"
          onChange={({ checked }) => props.controller.setZoomToCursor(checked)}
        >
          <Text class="text-sm text-foreground">{L.view.zoomToCursor}</Text>
        </Switch>
      </View>

      <View class="gap-2">
        <Heading>{L.view.position}</Heading>
        <Text class="text-xs text-muted-foreground">{L.view.anchor}</Text>
        <View class="gap-1">
          <Each of={ANCHOR_ROWS} key={(row) => row.join("-")}>
            {(row) => (
              <View class="flex-row gap-1">
                <Each of={row()} key={(value) => value}>
                  {(value) => (
                    <Button
                      testID={`view-anchor-${value()}`}
                      accessibilityLabel={`Anchor ${anchorLabel(catalog(), value())}`}
                      variant={viewOf()?.anchor === value() ? "primary" : "outline"}
                      onPress={() => props.controller.setAnchor(value())}
                    >
                      <Text>{anchorLabel(catalog(), value())}</Text>
                    </Button>
                  )}
                </Each>
              </View>
            )}
          </Each>
        </View>
        <Each
          of={[
            { key: "x", label: L.view.shiftX, index: 0 },
            { key: "y", label: L.view.shiftY, index: 1 },
          ]}
          key={(row) => row.key}
        >
          {(row) => (
            <View class="flex-row items-end gap-2">
              <View class="w-28">
                <Field
                  label={row().label}
                  value={shiftDraft()[row().index]}
                  onChange={({ value }) => {
                    const drafts = [...shiftDraft()] as [string, string];
                    drafts[row().index] = value;
                    shiftDraft.set(drafts);
                  }}
                  onSubmit={() => commitDraftShift()}
                  returnKeyType="done"
                />
              </View>
              <Button
                testID={`view-shift-${row().key}-minus`}
                accessibilityLabel={`${row().label} minus 1`}
                onPress={() =>
                  commitShift({
                    [row().index]: (viewOf()?.shift[row().index] ?? 0) - 1,
                  })
                }
              >
                <Text>−</Text>
              </Button>
              <Button
                testID={`view-shift-${row().key}-plus`}
                accessibilityLabel={`${row().label} plus 1`}
                onPress={() =>
                  commitShift({
                    [row().index]: (viewOf()?.shift[row().index] ?? 0) + 1,
                  })
                }
              >
                <Text>+</Text>
              </Button>
            </View>
          )}
        </Each>
        <Switch
          checked={viewOf()?.is_shift_past_edges ?? false}
          accessibilityLabel={L.view.shiftPastEdges}
          testID="view-shift-past-edges"
          onChange={({ checked }) => props.controller.setShiftPastEdges(checked)}
        >
          <Text class="text-sm text-foreground">{L.view.shiftPastEdges}</Text>
        </Switch>
        <Button
          testID="view-reset-position"
          accessibilityLabel={L.view.resetPosition}
          onPress={() => props.controller.resetZoom()}
        >
          <Text>{L.view.resetPosition}</Text>
        </Button>
      </View>

      <View class="gap-2">
        <Heading>{L.view.picture}</Heading>
        <Each
          of={(catalog()?.picture_fields ?? []).filter((field) => field.kind === "adjust")}
          key={(field) => field.field}
        >
          {(field) => (
            <PictureSlider
              controller={props.controller}
              field={field()}
              value={pictureValue(field())}
            />
          )}
        </Each>
        <Button
          testID="view-reset-adjust"
          accessibilityLabel={L.view.resetAdjust}
          onPress={() => props.controller.resetAdjust()}
        >
          <Text>{L.view.resetAdjust}</Text>
        </Button>
      </View>

      <View class="gap-2">
        <Heading>{L.view.effects}</Heading>
        <Each
          of={(catalog()?.picture_fields ?? []).filter((field) => field.kind === "effect")}
          key={(field) => field.field}
        >
          {(field) => (
            <Switch
              checked={effectOn(field().field)}
              accessibilityLabel={field().label}
              testID={`view-effect-${field().field}`}
              onChange={({ checked }) => props.controller.setPictureField(field().field, checked)}
            >
              <Text class="text-sm text-foreground">{field().label}</Text>
            </Switch>
          )}
        </Each>
        <Each
          of={(catalog()?.picture_fields ?? []).filter((field) => field.kind === "amount")}
          key={(field) => field.field}
        >
          {(field) => (
            <PictureSlider
              controller={props.controller}
              field={field()}
              value={pictureValue(field())}
            />
          )}
        </Each>
        <Button
          testID="view-reset-picture"
          accessibilityLabel={L.view.resetPicture}
          onPress={() => props.controller.resetPicture()}
        >
          <Text>{L.view.resetPicture}</Text>
        </Button>
      </View>

      <View class="gap-1">
        <Text class="text-xs text-muted-foreground">
          {`${L.diagnostics.lastCommand}: ${
            props.view().lastCommands.length === 0
              ? "none"
              : props.view().lastCommands.join(" · ")
          }`}
        </Text>
        <If when={props.view().notice !== null}>
          <Text testID="view-notice" class="text-xs text-muted-foreground">
            {props.view().notice ?? ""}
          </Text>
        </If>
      </View>

      <CropRatioDialog
        open={dialogOpen()}
        onOpenChange={(open) => dialogOpen.set(open)}
        controller={props.controller}
      />
    </View>
  );
}

/** A catalogue anchor's label, by value. */
function anchorLabel(catalog: ViewPlaybackCatalog | null, value: string): string {
  return catalog?.anchors.find((anchor) => anchor.value === value)?.label ?? value;
}
