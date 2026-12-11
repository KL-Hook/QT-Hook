import { Download, Package, Puzzle, Settings } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { QTHook_Icon } from "@/components/icons";
import {
  Sidebar,
  SidebarFooter,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarSeparator,
  useSidebar,
} from "@/components/ui/sidebar";
import { getDownloadMessages, translations, type LanguageCode } from "@/lib/i18n";
import { startWindowDrag } from "@/lib/window";

export type Page = "download" | "plugins" | "dependencies" | "settings";

export function AppSidebar({ language, page, onPageChange }: {
  language: LanguageCode;
  page: Page;
  onPageChange: (page: Page) => void;
}) {
  const t = translations[language];
  const messages = getDownloadMessages(language);
  const { setOpenMobile } = useSidebar();
  const pages = [
    { id: "download", label: messages.download, icon: Download },
    { id: "plugins", label: messages.plugins, icon: Puzzle },
    { id: "dependencies", label: messages.dependencies, icon: Package },
  ] as const;
  function navigate(next: Page) {
    onPageChange(next);
    setOpenMobile(false);
  }
  return (
    <Sidebar>
      <SidebarHeader
        className={isTauri() ? "titlebar-drag px-4 py-4" : "px-4 py-4"}
        onMouseDown={startWindowDrag}
      >
        <div className="flex h-10 items-center gap-3">
          <QTHook_Icon className="h-8 w-11 shrink-0 text-sidebar-foreground" />
          <span className="text-base font-semibold tracking-tight">
            QT-Hook
          </span>
        </div>
      </SidebarHeader>
      <nav aria-label={messages.navigation} className="min-h-0 flex-1 overflow-y-auto px-3">
        <SidebarMenu>
          {pages.map(({ id, label, icon: Icon }) => (
            <SidebarMenuItem key={id}>
              <SidebarMenuButton type="button" className="h-9 gap-3" isActive={page === id}
                aria-current={page === id ? "page" : undefined} onClick={() => navigate(id)}>
                <Icon aria-hidden="true" />
                <span>{label}</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          ))}
        </SidebarMenu>
      </nav>
      <SidebarSeparator className="mx-3 data-horizontal:w-auto" />
      <SidebarFooter className="px-3 py-3">
        <nav aria-label={t.preferences}>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton type="button" className="h-9 gap-3" isActive={page === "settings"}
                aria-current={page === "settings" ? "page" : undefined} onClick={() => navigate("settings")}>
                <Settings aria-hidden="true" />
                <span>{t.settings}</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </nav>
      </SidebarFooter>
    </Sidebar>
  );
}
