import type { ComponentType } from "react";
import type { PluginViewMeta } from "@pi-desktop/shared";
import type { WorkPanelTab } from "../../lib/work-panel-tabs";
import { pluginWorkPanelTab, toolWorkPanelTab } from "../../lib/work-panel-tabs";
import { pluginViewIcon, pluginViewInitial } from "../../lib/plugin-view-icons";
import { IconBot, IconDiff, IconFileText, IconPlug, IconPlus, IconTerminal, type IconProps } from "../icons";

export const TAB_ICONS = { new: IconPlus, review: IconDiff, file: IconFileText, plugin: IconPlug, subagent: IconBot, "ssh-terminal": IconTerminal } as const;
export type WorkPanelTool = { id: string; tab: WorkPanelTab; label: string; icon: ComponentType<IconProps> | null; initial?: string; description?: string; shortcut?: string };

export function tabLabel(tab: WorkPanelTab, t: (key: string) => string, pluginViews: PluginViewMeta[]) {
  if (tab.kind === "ssh-terminal") return tab.label ?? t("sshTerminal:terminals");
  if (tab.kind === "plugin") {
    if (tab.resource === "pi.browser/browser" && tab.label) return tab.label;
    const view = pluginViews.find((candidate) => candidate.ref === tab.resource);
    return view?.title ?? tab.resource ?? t("panel.tabs.plugin");
  }
  if (tab.kind === "new") return t("panel.new.title");
  if (tab.kind === "subagent") return tab.label ?? t("panel.tabs.subagent");
  if (tab.kind !== "file") return t(`panel.tabs.${tab.kind}`);
  return (tab.resource ?? "").split("/").filter(Boolean).pop() || t("panel.tabs.file");
}

export function workPanelTools(t: (key: string) => string, pluginViews: PluginViewMeta[]): WorkPanelTool[] {
  return [
    { id: "review", tab: toolWorkPanelTab("review"), label: t("panel.tabs.review"), icon: IconDiff },
    ...pluginViews.map((view) => {
      const Icon = pluginViewIcon(view.icon);
      return { id: view.ref, tab: pluginWorkPanelTab(view.pluginId, view.viewId), label: view.title,
        icon: Icon, ...(Icon ? {} : { initial: pluginViewInitial(view.title) }), description: view.pluginName };
    }),
  ];
}
