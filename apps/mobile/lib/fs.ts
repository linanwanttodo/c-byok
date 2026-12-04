// 桌面端目录浏览：ACP 会话选择工作目录。
import { request } from "./gateway";

export interface DirectoryEntry {
  name: string;
  path: string;
}

export interface DirectoryListing {
  path: string;
  parent: string | null;
  entries: DirectoryEntry[];
}

export function parentDirectory(path: string): string | null {
  if (path === "/") return null;
  const trimmed = path.replace(/\/+$/, "");
  const index = trimmed.lastIndexOf("/");
  if (index < 0) return null;
  return index === 0 ? "/" : trimmed.slice(0, index);
}

function childPath(base: string, name: string): string {
  if (name.startsWith("/")) return name;
  return base.endsWith("/") ? `${base}${name}` : `${base}/${name}`;
}

export async function desktopHome(): Promise<string> {
  try {
    const info = (await request("desktop_info")) as { home?: unknown } | undefined;
    return typeof info?.home === "string" && info.home.startsWith("/") ? info.home : "/";
  } catch {
    return "/";
  }
}

export async function browseDirectories(path: string): Promise<DirectoryListing> {
  const data = (await request("fs_browse", { path })) as Record<string, unknown> | undefined;
  if (!data || typeof data !== "object") {
    throw new Error("桌面端返回了无法识别的目录列表");
  }
  const current = typeof data.path === "string" ? data.path : path;
  const rawEntries = Array.isArray(data.entries)
    ? data.entries
    : Array.isArray(data.items)
      ? data.items
      : Array.isArray(data.dirs)
        ? data.dirs
        : Array.isArray(data.directories)
          ? data.directories
          : null;
  if (!rawEntries) throw new Error("桌面端返回了无法识别的目录列表");

  const entries: DirectoryEntry[] = [];
  for (const raw of rawEntries) {
    if (typeof raw === "string") {
      entries.push({ name: raw, path: childPath(current, raw) });
      continue;
    }
    if (!raw || typeof raw !== "object") continue;
    const item = raw as Record<string, unknown>;
    const name = typeof item.name === "string"
      ? item.name
      : typeof item.path === "string"
        ? item.path.replace(/\/+$/, "").split("/").pop() ?? ""
        : "";
    if (!name) continue;
    const directory = item.is_dir === true
      || item.isDir === true
      || item.isDirectory === true
      || item.kind === "directory"
      || item.kind === "dir"
      || item.type === "directory"
      || item.type === "dir"
      || (item.is_dir === undefined
        && item.isDir === undefined
        && item.isDirectory === undefined
        && item.kind === undefined
        && item.type === undefined);
    if (!directory) continue;
    entries.push({
      name,
      path: typeof item.path === "string" ? item.path : childPath(current, name),
    });
  }

  return {
    path: current,
    parent: data.parent === null
      ? null
      : typeof data.parent === "string"
        ? data.parent
        : parentDirectory(current),
    entries: entries.sort((left, right) => left.name.localeCompare(right.name)),
  };
}
