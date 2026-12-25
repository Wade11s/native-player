// The `ui` layer's gallery: every control in its variants and states, as
// the Design Guides ask an app to keep. It is also the harness the ui tests
// drive (`src/ui/gallery.test.tsx`), including the reactive-prop proofs.
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import {
  Button,
  type ButtonVariant,
  Dialog,
  Field,
  Icon,
  type IconTone,
  Select,
  Slider,
  Switch,
} from "./index";

const variant = signal<ButtonVariant>("primary");
const tone = signal<IconTone>("primary");
const muted = signal(false);
const volume = signal(60);
const quality = signal<string | null>("high");
const dialogOpen = signal(false);
const reset = signal(false);
const nickname = signal("");
const submitted = signal(false);

const qualities = [
  { value: "low", title: "Low" },
  { value: "high", title: "High" },
  { value: "best", title: "Best" },
];

function Gallery() {
  const cycleVariant = () => {
    const next: ButtonVariant = variant() === "primary" ? "ghost" : "primary";
    variant.set(next);
    tone.set(next === "primary" ? "primary" : "muted-foreground");
  };

  return (
    <View class="flex-1 items-center justify-center gap-6 bg-background p-6">
      <View class="w-96 max-w-full gap-5 rounded-(--radius) border border-border bg-card p-6 shadow-lg">
        <Text role="header" class="text-base font-semibold text-foreground">
          ui gallery
        </Text>

        {/* Reactive props: the button variant and the icon tone are bound
            to signals, so restyling after mount proves the components read
            their props in JSX bindings, not snapshots from the body. */}
        <View class="gap-2">
          <Text testID="gallery-variant" class="text-xs text-muted-foreground">
            {`variant: ${variant()} · tone: ${tone()}`}
          </Text>
          <View class="flex-row items-center gap-2">
            <Button variant={variant()} onPress={() => {}} testID="gallery-variant-button">
              <Text>Bound</Text>
            </Button>
            <Icon name="moon" tone={tone()} testID="gallery-tone-icon" />
            <Button
              size="icon"
              accessibilityLabel="Cycle variant"
              testID="gallery-cycle-button"
              onPress={cycleVariant}
            >
              <Icon name="chevron-down" />
            </Button>
          </View>
        </View>

        <View class="flex-row items-center justify-between gap-3">
          <Text class="text-sm text-foreground">Mute audio</Text>
          <Switch
            checked={muted()}
            onChange={({ checked }) => muted.set(checked)}
            accessibilityLabel="Mute audio"
            testID="gallery-switch"
          />
        </View>

        <View class="gap-2">
          <Text class="text-sm text-foreground">{`Volume: ${volume()}%`}</Text>
          <Slider
            value={volume()}
            min={0}
            max={100}
            accessibilityLabel="Volume"
            testID="gallery-slider"
            onChange={({ value }) => volume.set(typeof value === "number" ? value : value[1])}
          />
        </View>

        <View class="gap-2">
          <Text class="text-sm text-foreground">{`Quality: ${quality() ?? "none"}`}</Text>
          <Select
            items={qualities}
            value={quality()}
            placeholder="Choose quality"
            accessibilityLabel="Playback quality"
            testID="gallery-select"
            onChange={({ value }) => quality.set(value)}
          />
        </View>

        <View class="gap-2">
          <Field
            label="Nickname"
            value={nickname()}
            onChange={({ value }) => {
              nickname.set(value);
              submitted.set(false);
            }}
            onSubmit={() => submitted.set(true)}
            returnKeyType="done"
            help="Shown on the gallery only."
          />
          <If when={submitted()}>
            <Text testID="gallery-submitted" class="text-xs text-muted-foreground">
              {`Submitted: ${nickname()}`}
            </Text>
          </If>
        </View>

        <Button variant="outline" onPress={() => dialogOpen.set(true)} testID="gallery-dialog-open">
          <Text>Show dialog</Text>
        </Button>
        <If when={reset()}>
          <Text testID="gallery-reset" class="text-xs text-muted-foreground">
            Settings were reset.
          </Text>
        </If>
      </View>

      <Dialog
        open={dialogOpen()}
        onOpenChange={(open) => dialogOpen.set(open)}
        title="Reset settings?"
        description="This returns every parameter to its default value."
        testID="gallery-dialog"
        footer={
          <>
            <Button variant="secondary" onPress={() => dialogOpen.set(false)} testID="gallery-dialog-cancel">
              <Text>Cancel</Text>
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                reset.set(true);
                dialogOpen.set(false);
              }}
              testID="gallery-dialog-confirm"
            >
              <Text>Reset</Text>
            </Button>
          </>
        }
      >
        <Text class="text-sm text-muted-foreground">The action cannot be undone.</Text>
      </Dialog>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Gallery />
    </View>
  </Window>
));
