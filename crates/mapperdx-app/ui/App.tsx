import { keymap, mount, Text, View } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { CenterWorkspace } from "./components/CenterWorkspace";
import { CoverModal } from "./components/CoverModal";
import { ExportModal } from "./components/ExportModal";
import { RightPanel } from "./components/RightPanel";
import { SettingsModal } from "./components/SettingsModal";
import { ActivityBar, SidebarPanel } from "./components/Sidebar";
import { StatusBar } from "./components/StatusBar";
import { TopBar, useApplicationMenu } from "./components/TopBar";
import {
  bootStore,
  handleDroppedUris,
  settings,
  showSidebar,
  toastMessage,
  togglePlay,
} from "./store";

function App() {
  useApplicationMenu();
  keymap.bind(
    "space",
    () => {
      void togglePlay();
    },
    { when: "notEditing", overFocused: "pointer" },
  );
  const swapped = () => settings().swap_layout;

  return (
    <View
      class="flex-1 flex-col relative bg-background"
      onFileDrop={(ev) => {
        if (ev?.uris && ev.uris.length > 0) {
          handleDroppedUris(ev.uris);
        }
      }}
    >
      <TopBar />

      <View class="flex-1 flex-row min-h-0">
        <ActivityBar />

        <ResizablePanelGroup
          axis="horizontal"
          class="flex-1 min-w-0 min-h-0"
          handleClass="bg-border group-hover:bg-foreground/35 transition-colors"
        >
          <ResizablePanel
            size={232}
            minSize={204}
            maxSize={360}
            visible={showSidebar()}
          >
            <SidebarPanel />
          </ResizablePanel>

          <If
            when={!swapped()}
            else={
              <>
                <ResizablePanel size={620} minSize={440} maxSize={960}>
                  <RightPanel />
                </ResizablePanel>
                <ResizablePanel minSize={280}>
                  <CenterWorkspace />
                </ResizablePanel>
              </>
            }
          >
            <ResizablePanel minSize={280}>
              <CenterWorkspace />
            </ResizablePanel>
            <ResizablePanel size={620} minSize={440} maxSize={960}>
              <RightPanel />
            </ResizablePanel>
          </If>
        </ResizablePanelGroup>
      </View>

      <StatusBar />
      <SettingsModal />
      <ExportModal />
      <CoverModal />

      <If when={toastMessage() !== null}>
        <View class="absolute bottom-11 right-4 px-3.5 h-8 rounded-[8px] bg-popover border border-input items-center justify-center pointer-events-none">
          <Text class="text-[13px] font-medium text-foreground">
            {toastMessage() ?? ""}
          </Text>
        </View>
      </If>
    </View>
  );
}

void bootStore();
mount(App);
