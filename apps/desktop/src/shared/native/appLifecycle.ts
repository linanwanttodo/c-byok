import { getVersion, setDockVisibility } from "@tauri-apps/api/app";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { relaunch } from "@tauri-apps/plugin-process";
import { api, type DesktopSettings, type UpdateMirror } from "../api";
import { desktopPlatform } from "./platform";

export type { UpdateMirror };

export function hasNativeAppLifecycle(): boolean {
  return isTauri();
}

export function hasDockVisibilitySetting(): boolean {
  return hasNativeAppLifecycle() && desktopPlatform() === "macos";
}

export async function currentAppVersion(): Promise<string> {
  return hasNativeAppLifecycle() ? getVersion() : "dev";
}

export async function readAutostart(): Promise<boolean> {
  return isEnabled();
}

export async function writeAutostart(enabled: boolean): Promise<void> {
  await (enabled ? enable() : disable());
}

export async function readDesktopSettings(): Promise<DesktopSettings> {
  return api.desktopSettings();
}

export async function writeSilentStart(silentStart: boolean): Promise<void> {
  const settings = await readDesktopSettings();
  await api.setDesktopSettings({ ...settings, silent_start: silentStart });
}

export async function writeUpdateMirror(mirror: UpdateMirror): Promise<void> {
  const settings = await readDesktopSettings();
  await api.setDesktopSettings({ ...settings, update_mirror: mirror });
}

export async function writeUpdatesPaused(paused: boolean): Promise<void> {
  const settings = await readDesktopSettings();
  await api.setDesktopSettings({ ...settings, updates_paused: paused });
}

export async function writeDockIconVisibility(visible: boolean): Promise<void> {
  const settings = await readDesktopSettings();
  await setDockVisibility(visible);
  try {
    await api.setDesktopSettings({ ...settings, show_dock_icon: visible });
  } catch (cause) {
    await setDockVisibility(settings.show_dock_icon).catch(() => {});
    throw cause;
  }
}

export type AppUpdate = {
  version: string;
  install(): Promise<void>;
  close(): Promise<void>;
};

type PortableUpdateInfo = {
  version: string;
};

type UpdateCommandInfo = {
  version: string;
  currentVersion: string;
};

export async function checkForUpdate(): Promise<AppUpdate | null> {
  if (desktopPlatform() === "windows") {
    const update = await invoke<PortableUpdateInfo | null>("check_portable_update");
    if (!update) return null;
    return {
      version: update.version,
      install: () => invoke("install_portable_update", { expectedVersion: update.version }),
      close: async () => {},
    };
  }

  const update = await invoke<UpdateCommandInfo | null>("check_update");
  if (!update) return null;
  return {
    version: update.version,
    install: async () => {
      await invoke("install_update");
      await relaunch();
    },
    close: async () => {},
  };
}

export async function installUpdate(update: AppUpdate): Promise<void> {
  await update.install();
}
