// The Move to Trash UI's pure-headless test screen (P3.5, issue #29).
//
// The **real** confirmation (`showAlert`, answered by `app.onDialog`) over a
// **stubbed** trash executor: no test moves a real file, and the real
// `NSFileManager` call is proved separately in Rust
// (`media_lists_trash_real.rs`, which puts its own temp file straight back).
//
// The steps a run records are the ordering proof: `release` must come before
// `trash`, and a failure must `reload` rather than fall back to a permanent
// delete. The bookmark port is wired to a counter a test reads: it must stay
// zero.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button, showAlert } from "../../../ui";
import { executeMoveToTrash, type DeleteModeValue, type TrashOutcome } from "../trash";

const steps = signal<string[]>([]);
const notices = signal<string[]>([]);
const outcomes = signal<string[]>([]);
const bookmarkCalls = signal(0);
const releaseCalls = signal(0);
const requests = signal<string[]>([]);

const mode = signal<DeleteModeValue>("trash");
const deletable = signal(true);
const trashSucceeds = signal(true);
const exists = signal(true);
const ask = signal(true);

const PATH = "/tmp/np-i29-trash-preview/My Video.mp4";

async function run(): Promise<void> {
  const outcome: TrashOutcome = await executeMoveToTrash({
    path: PATH,
    fileName: "My Video.mp4",
    isDeletable: deletable(),
    deleteMode: mode(),
    askBeforeDelete: ask(),
    confirm: async (request) => {
      requests.set([
        ...requests(),
        `${request.title}|${request.description}|${request.confirm}|${String(request.destructive)}|${String(request.cancel)}`,
      ]);

      return showAlert({
        title: request.title,
        description: request.description,
        confirm: request.confirm,
        destructive: request.destructive,
        cancel: request.cancel,
      });
    },
    trash: async () => {
      if (trashSucceeds()) return { ok: true as const, trashPath: "/Users/test/.Trash/My Video.mp4" };
      return { ok: false as const, error: "The operation couldn't be completed. (NSFileWriteUnknownErrorDomain error 4.)" };
    },
    session: {
      release: () => {
        releaseCalls.set(releaseCalls() + 1);
      },
      reload: () => {},
      goOnFromDeleted: () => {},
    },
    lists: { removeFile: () => 0 },
    bookmarks: { removeFile: () => bookmarkCalls.set(bookmarkCalls() + 1) },
    fileExists: () => exists(),
    notify: (message) => notices.set([...notices(), message]),
    logStep: (step) => steps.set([...steps(), step]),
  });

  outcomes.set([
    ...outcomes(),
    `attempted=${String(outcome.attempted)},trashed=${String(outcome.trashed)},releasedFirst=${String(outcome.releasedFirst)},notice=${outcome.notice === null ? "none" : "yes"}`,
  ]);
}

function Probe(props: { id: string; label: string; onPress: () => void }) {
  return (
    <Button size="sm" testID={props.id} onPress={() => props.onPress()}>
      {props.label}
    </Button>
  );
}

function Line(props: { name: string; value: string }) {
  return <Text class="text-xs text-muted-foreground">{`${props.name}=${props.value}`}</Text>;
}

/** The preview screen. */
export function TrashPreview() {
  return (
    <Window id="trash-preview" title="Trash preview" defaultSize={{ width: 900, height: 620 }}>
      <View class="flex-1 gap-3 bg-background p-4">
        <View class="flex-row flex-wrap gap-2">
          <Probe id="probe-run" label="Run delete" onPress={() => void run()} />
          <Probe id="probe-permanent" label="Permanent mode" onPress={() => mode.set("permanent")} />
          <Probe id="probe-trash-mode" label="Trash mode" onPress={() => mode.set("trash")} />
          <Probe id="probe-not-deletable" label="Not deletable" onPress={() => deletable.set(false)} />
          <Probe id="probe-deletable" label="Deletable" onPress={() => deletable.set(true)} />
          <Probe id="probe-fail" label="Trash fails" onPress={() => trashSucceeds.set(false)} />
          <Probe id="probe-succeed" label="Trash succeeds" onPress={() => trashSucceeds.set(true)} />
          <Probe id="probe-no-ask" label="No confirmation" onPress={() => ask.set(false)} />
          <Probe id="probe-missing" label="File is gone" onPress={() => exists.set(false)} />
          <Probe
            id="probe-reset"
            label="Reset"
            onPress={() => {
              steps.set([]);
              notices.set([]);
              outcomes.set([]);
              requests.set([]);
              bookmarkCalls.set(0);
              releaseCalls.set(0);
              mode.set("trash");
              deletable.set(true);
              trashSucceeds.set(true);
              exists.set(true);
              ask.set(true);
            }}
          />
        </View>

        <Line name="steps" value={JSON.stringify(steps())} />
        <Line name="notices" value={JSON.stringify(notices())} />
        <Line name="outcomes" value={JSON.stringify(outcomes())} />
        <Line name="requests" value={JSON.stringify(requests())} />
        <Line name="bookmark-calls" value={String(bookmarkCalls())} />
        <Line name="release-calls" value={String(releaseCalls())} />
      </View>
    </Window>
  );
}

mount(TrashPreview);
