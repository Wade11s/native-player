// Native-window and OS-global behavior test host (NEVER imported by App.tsx).
// Every timer and handle is cleaned up on unmount. Mounting opens no SettingsStore.

import { cleanup, mount, signal, Text, View, openUrl } from "nsh";
import { Window } from "nsh/desktop";
import { MediaSession, Panel, PlayerEngine, SettingsStore, VideoGrid } from "player-core";

import { Button } from "../../ui";
import { createRustMediaSessionPort } from "../mediaSession/mediaSessionBridge";
import {
  createMediaSessionController,
  type MediaSessionController,
} from "../mediaSession/mediaSessionController";
import type { MediaSessionEffect } from "../mediaSession/types";

const SILENT_OPTIONS = JSON.stringify({ ao: "null", volume: "0", muted: "yes" });
const PROBE_TITLE = "Native Round Probe";
const CLIP_PATH = VideoGrid.testMedia()[0] ?? "";

function NativeOsCheckWindow() {
  const sessionId = signal<string | null>(null);
  const sessionLine = signal("session=none");
  const mediaLine = signal("media=none");
  const effectLine = signal("effect=none");
  const openPanelLine = signal("openPanel=none");
  const savePanelLine = signal("savePanel=none");
  const urlLine = signal("url=none");
  const actionLog = signal<string[]>([]);

  const note = (s: string): void => actionLog.set([...actionLog(), s]);

  let media: MediaSessionController | null = null;

  const readMediaLine = (): string => {
    if (media === null) return "media=disposed";
    const snap = media.snapshot();
    if (snap === null) return `media=null notice=${media.notice() ?? "none"}`;
    const np = snap.nowPlayingInfo;
    return [
      `media=snapshot`,
      `sessionActive=${snap.sessionActive}`,
      `targets=${snap.targets}`,
      `title=${np ? np.title : "null"}`,
      `duration=${np && np.durationSeconds !== null ? Math.round(np.durationSeconds) : "null"}`,
      `rate=${np && np.playbackRate !== null ? np.playbackRate : "null"}`,
      `playbackState=${snap.playbackState ?? "null"}`,
      `notice=${media.notice() ?? "none"}`,
    ].join(" ");
  };

  const applyMediaEffect = (effectItem: MediaSessionEffect): void => {
    effectLine.set(`effect=${JSON.stringify(effectItem)}`);
    const sid = sessionId();
    if (effectItem.kind === "triggerAction") {
      note(`mediaAction:${effectItem.actionId}`);
      if (sid === null) return;
      if (effectItem.actionId === "playback.play") PlayerEngine.play(sid);
      else if (effectItem.actionId === "playback.pause") PlayerEngine.pause(sid);
      else if (effectItem.actionId === "playback.playPause") PlayerEngine.togglePause(sid);
      else if (effectItem.actionId === "playback.stop") PlayerEngine.stop(sid);
      else if (effectItem.actionId === "playback.seekForwardShort") {
        PlayerEngine.seekRelative(sid, 10_000, false);
      }
    } else if (effectItem.kind === "seekAbsolute") {
      note(`mediaSeek:${effectItem.positionMs}`);
      PlayerEngine.seekAbsolute(effectItem.cellId, effectItem.positionMs, true);
    }
  };

  const timer = setInterval(() => {
    const sid = sessionId();
    if (sid !== null) {
      const s = PlayerEngine.snapshot().find((row) => row.id === sid);
      if (s !== undefined) {
        sessionLine.set(
          `session=live id=${s.id} status=${s.status} playback=${s.playback} pos=${Math.round(s.positionMs)} w=${s.videoWidth} h=${s.videoHeight} err=${s.error ?? ""}`,
        );
        if (media !== null) {
          try {
            media.setContext({
              cells: [
                {
                  id: sid,
                  title: PROBE_TITLE,
                  uriName: "native-round-probe.mp4",
                  durationMs: s.durationMs || 30_000,
                  positionMs: s.positionMs,
                  rate: s.rate,
                  isPaused: s.playback !== "playing",
                  isLoaded: s.status === "ready",
                  isSeekable: true,
                },
              ],
              activeCellId: sid,
              anyUnpaused: s.playback === "playing",
            });
            media.refresh();
            media.tick();
          } catch {
            // Refusals are surfaced through controller notice.
          }
        }
      } else {
        sessionLine.set("session=closed");
      }
    }
    if (media !== null) mediaLine.set(readMediaLine());
  }, 500);
  cleanup(() => clearInterval(timer));

  cleanup(() => {
    if (media !== null) {
      media.dispose();
      media = null;
    }
    const sid = sessionId();
    if (sid !== null) {
      try {
        PlayerEngine.closeSession(sid);
      } catch {
        // Session already closed.
      }
    }
  });

  function countsLine(): string {
    actionLog();
    sessionId();
    return `msHandles=${MediaSession.count()} ssHandles=${SettingsStore.count()}`;
  }

  return (
    <Window id="native-os-check" title="Native OS Check Probe" defaultSize={{ width: 1280, height: 860 }}>
      <View class="flex-1 gap-4 bg-background p-5">
        <Text role="header" class="text-base font-semibold text-foreground">
          Native OS Global Behavior Probe
        </Text>
        <View class="flex-row flex-wrap gap-2">
          <Button testID="np-open-session" onPress={() => {
            if (sessionId() === null) {
              const id = PlayerEngine.createSession(CLIP_PATH, SILENT_OPTIONS);
              sessionId.set(id);
              note("session:open");
            }
          }}>
            <Text>Open silent session</Text>
          </Button>
          <Button testID="np-np-start" onPress={() => {
            if (media === null) {
              media = createMediaSessionController({
                port: createRustMediaSessionPort(),
                native: true,
                config: {
                  targetPolicy: "active",
                  mediaKeysBackground: true,
                  dataDir: `/tmp/np-native-ms-${crypto.randomUUID()}`,
                },
                applyEffect: applyMediaEffect,
              });
              media.setEnabled(true);
              mediaLine.set(readMediaLine());
              note("np:start");
            }
          }}>
            <Text>Start native Now Playing</Text>
          </Button>
          <Button testID="np-cmd-pause" onPress={() => {
            media?.handleCommand("pauseCommand");
            media?.refresh();
            note("np:cmdPause");
          }}>
            <Text>Pause via media command</Text>
          </Button>
          <Button testID="np-cmd-play" onPress={() => {
            media?.handleCommand("playCommand");
            media?.refresh();
            note("np:cmdPlay");
          }}>
            <Text>Play via media command</Text>
          </Button>
          <Button testID="np-np-dispose" onPress={() => {
            if (media !== null) {
              media.dispose();
              media = null;
              mediaLine.set(readMediaLine());
              note("np:dispose");
            }
          }}>
            <Text>Dispose native Now Playing</Text>
          </Button>
          <Button testID="np-close-session" onPress={() => {
            const sid = sessionId();
            if (sid !== null) {
              PlayerEngine.closeSession(sid);
              sessionId.set(null);
              sessionLine.set("session=closedByUser");
            }
          }}>
            <Text>Close silent session</Text>
          </Button>
          <Button testID="np-inspect-panels" onPress={() => {
            void Panel.inspectOpenPanelDefaults().then((cfg) => {
              openPanelLine.set(JSON.stringify(cfg));
            });
            void Panel.inspectSavePanelDefaults("NativeProbe.gpls").then((cfg) => {
              savePanelLine.set(JSON.stringify(cfg));
            });
          }}>
            <Text>Inspect native panels</Text>
          </Button>
          <Button testID="np-open-url" onPress={() => {
            void openUrl("https://native-round.invalid/probe").then(() => {
              urlLine.set("url=resolved");
            }).catch((e: unknown) => urlLine.set(`url=error:${String(e)}`));
          }}>
            <Text>Open probe URL</Text>
          </Button>
        </View>

        <Text testID="np-session-line" class="text-xs text-muted-foreground">{sessionLine()}</Text>
        <Text testID="np-media-line" class="text-xs text-muted-foreground">{mediaLine()}</Text>
        <Text testID="np-effect-line" class="text-xs text-muted-foreground">{effectLine()}</Text>
        <Text testID="np-open-panel-json" class="text-xs text-muted-foreground">{openPanelLine()}</Text>
        <Text testID="np-save-panel-json" class="text-xs text-muted-foreground">{savePanelLine()}</Text>
        <Text testID="np-url-line" class="text-xs text-muted-foreground">{urlLine()}</Text>
        <Text testID="np-actions-line" class="text-xs text-muted-foreground">{`actions=${actionLog().join(",")}`}</Text>
        <Text testID="np-process-counts" class="text-xs text-muted-foreground">{countsLine()}</Text>
      </View>
    </Window>
  );
}

mount(() => <NativeOsCheckWindow />);
