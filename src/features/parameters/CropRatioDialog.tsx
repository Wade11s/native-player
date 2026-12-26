// The Crop Ratio dialog (P2.3, issue #18).
//
// Upstream `dialogs/crop.py`: choose a shape from the presets, optionally give
// it to every open video, then Apply. The margins the shape needs are computed
// by the Rust planner from the frame (in video pixels, evenly off the two sides
// it is too long between) and shown here before Apply, so the user sees what
// will be cut.
//
// `src/ui`'s `Dialog` is controlled: `open` stays in sync through
// `onOpenChange`, which Escape and a backdrop press also call.

import { signal, Text, View } from "nsh";
import { Button, Dialog, Switch } from "../../ui";
import { PARAMETERS_LABELS as L } from "./labels";
import type { ViewPlaybackController } from "./viewPlaybackController";

/** The Crop Ratio dialog. */
export function CropRatioDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  controller: ViewPlaybackController;
}) {
  const catalog = () => props.controller.view().catalog;
  const chosen = signal<string>("16:9");
  const copyAll = signal<boolean>(false);

  const margins = () => props.controller.previewCrop(chosen());

  return (
    <Dialog
      open={props.open}
      onOpenChange={props.onOpenChange}
      title={L.view.cropDialogTitle}
      description={L.view.cropDialogDescription}
      testID="crop-dialog"
      footer={
        <View class="flex-row gap-2">
          <Button
            testID="crop-cancel"
            accessibilityLabel={L.view.cropCancel}
            onPress={() => props.onOpenChange(false)}
          >
            <Text>{L.view.cropCancel}</Text>
          </Button>
          <Button
            testID="crop-apply"
            accessibilityLabel={L.view.cropApply}
            variant="primary"
            onPress={() => {
              props.controller.setCropRatio(chosen(), copyAll());
              props.onOpenChange(false);
            }}
          >
            <Text>{L.view.cropApply}</Text>
          </Button>
        </View>
      }
    >
      <View class="flex-row flex-wrap gap-1.5">
        <Each of={catalog()?.crop_presets ?? []} key={(ratio) => ratio}>
          {(ratio) => (
            <Button
              testID={`crop-preset-${ratio()}`}
              accessibilityLabel={`Crop to ${ratio()}`}
              variant={chosen() === ratio() ? "primary" : "outline"}
              size="sm"
              onPress={() => chosen.set(ratio())}
            >
              <Text>{ratio()}</Text>
            </Button>
          )}
        </Each>
      </View>
      <View class="gap-1">
        <Text class="text-xs text-muted-foreground">{L.view.cropPreview}</Text>
        <Text testID="crop-preview" class="text-sm text-foreground">
          {`L ${margins()[0]} · T ${margins()[1]} · R ${margins()[2]} · B ${margins()[3]} ${L.view.cropMargins}`}
        </Text>
      </View>
      <Switch
        checked={copyAll()}
        accessibilityLabel={L.shared.copyToAll}
        testID="crop-copy-all"
        onChange={({ checked }) => copyAll.set(checked)}
      >
        <Text class="text-sm text-foreground">{L.shared.copyToAll}</Text>
      </Switch>
    </Dialog>
  );
}
