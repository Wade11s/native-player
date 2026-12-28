import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { ErrorBoundary } from "nsh";
import { Button } from "./src/ui";
import { AppShell } from "./src/features/shell/AppShell";

function App() {
  return (
    <ErrorBoundary
      fallback={(error, reset) => (
        <View class="flex-1 items-center justify-center bg-background p-6">
          <View class="w-96 max-w-full gap-4 rounded-(--radius) border border-destructive/30 bg-card p-6">
            <Text role="header" class="text-base font-semibold text-foreground">
              Something went wrong
            </Text>
            <Text class="text-sm text-muted-foreground">{String(error)}</Text>
            <Button variant="outline" onPress={reset} class="self-start">
              <Text>Try again</Text>
            </Button>
          </View>
        </View>
      )}
    >
      <AppShell />
    </ErrorBoundary>
  );
}

mount(() => (
  <Window id="main" title="NativePlayer" defaultSize={{ width: 1440, height: 900 }}>
    <View class="h-full flex-1 bg-background">
      <App />
    </View>
  </Window>
));
