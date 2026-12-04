// 本地会话存储：一个会话绑定一个 Agent（BYOK 模型或 ACP Agent）。
import AsyncStorage from "@react-native-async-storage/async-storage";
import { request, type ChatMessage } from "./gateway";

export type SessionAgent =
  | { kind: "byok"; model: string; label: string }
  | { kind: "acp"; id: string; label: string; cwd?: string };

export interface RemoteAgentInfo {
  id: string;
  label: string;
  iconKey: string;
  category: string;
}

export interface RemoteSessionGroup {
  agent: RemoteAgentInfo;
  count: number;
  updatedAt: number;
}

export interface Session {
  id: string;
  title: string;
  agent: SessionAgent | null;
  messages: ChatMessage[];
  updatedAt: number;
  remoteAgent?: RemoteAgentInfo;
  readOnly?: boolean;
  source?: string;
  path?: string;
}

export interface SessionSync {
  sessions: Session[];
  groups: RemoteSessionGroup[];
}

const STORAGE_KEY = "grok-build-sessions";

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : null;
}

function string(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

function isSession(value: unknown): value is Session {
  const session = value as Session | null;
  return (
    typeof session?.id === "string" &&
    typeof session.title === "string" &&
    Array.isArray(session.messages) &&
    typeof session.updatedAt === "number"
  );
}

function remoteAgent(value: unknown): RemoteAgentInfo | null {
  const agent = record(value);
  if (!agent) return null;
  const id = string(agent.kind);
  if (!id) return null;
  return {
    id,
    label: string(agent.label) ?? id,
    iconKey: string(agent.iconKey) ?? id,
    category: string(agent.category) ?? "",
  };
}

function remoteSession(value: unknown): Session | null {
  const item = record(value);
  if (!item) return null;
  const id = string(item.id);
  const updatedAt = typeof item.updatedAtMs === "number" ? item.updatedAtMs : null;
  if (!id || updatedAt === null) return null;
  const messages: ChatMessage[] = [];
  for (const raw of Array.isArray(item.messages) ? item.messages : []) {
    const message = record(raw);
    const role = message ? string(message.role) : null;
    const content = message ? string(message.content) : null;
    if ((role === "user" || role === "assistant") && content !== null) {
      messages.push({ role, content });
    }
  }
  const agent = remoteAgent(item.agent) ?? undefined;
  return {
    id,
    title: string(item.title) ?? "",
    agent: null,
    messages,
    updatedAt,
    remoteAgent: agent,
    readOnly: true,
    source: string(item.source) ?? undefined,
    path: string(item.path) ?? undefined,
  };
}

function remoteGroups(value: unknown): RemoteSessionGroup[] {
  const groups: RemoteSessionGroup[] = [];
  for (const raw of Array.isArray(value) ? value : []) {
    const item = record(raw);
    if (!item) continue;
    const agent = remoteAgent(item.agent);
    if (!agent) continue;
    groups.push({
      agent,
      count: typeof item.count === "number" ? item.count : 0,
      updatedAt: typeof item.updatedAtMs === "number" ? item.updatedAtMs : 0,
    });
  }
  return groups;
}

export async function loadSessions(): Promise<Session[]> {
  try {
    const raw = await AsyncStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isSession).sort((left, right) => right.updatedAt - left.updatedAt);
  } catch {
    return [];
  }
}

export async function saveSession(session: Session): Promise<void> {
  const sessions = await loadSessions();
  const next = [session, ...sessions.filter((item) => item.id !== session.id)];
  await AsyncStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  void request("sessions_save", { session }).catch(() => undefined);
}

export async function deleteSession(id: string): Promise<void> {
  const sessions = await loadSessions();
  await AsyncStorage.setItem(
    STORAGE_KEY,
    JSON.stringify(sessions.filter((session) => session.id !== id)),
  );
  void request("sessions_delete", { id }).catch(() => undefined);
}

/** 以桌面端为事实来源合并本地缓存；离线时保留本地列表与本地分组。 */
export async function syncSessions(): Promise<SessionSync> {
  const local = await loadSessions();
  try {
    const payload = (await request("sessions_list")) as unknown;
    const data = record(payload);
    if (!data || !Array.isArray(data.sessions)) {
      throw new Error("桌面端返回了无法识别的会话列表");
    }
    const remote = data.sessions
      .map(remoteSession)
      .filter((session): session is Session => session !== null);
    const groups = remoteGroups(data.groups);

    const byId = new Map<string, Session>(local.map((session) => [session.id, session]));
    for (const incoming of remote) {
      const current = byId.get(incoming.id);
      if (!current) {
        byId.set(incoming.id, incoming);
        continue;
      }
      const incomingNewer = incoming.updatedAt >= current.updatedAt;
      byId.set(incoming.id, {
        ...current,
        title: incomingNewer && incoming.title ? incoming.title : current.title,
        messages: incomingNewer ? incoming.messages : current.messages,
        updatedAt: Math.max(current.updatedAt, incoming.updatedAt),
        remoteAgent: incoming.remoteAgent ?? current.remoteAgent,
        source: incoming.source ?? current.source,
        path: incoming.path ?? current.path,
        readOnly: current.agent ? false : true,
      });
    }

    const merged = [...byId.values()].sort((left, right) => right.updatedAt - left.updatedAt);
    await AsyncStorage.setItem(STORAGE_KEY, JSON.stringify(merged));
    return { sessions: merged, groups };
  } catch {
    return { sessions: local, groups: [] };
  }
}

export function createSession(): Session {
  return {
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
    title: "新会话",
    agent: null,
    messages: [],
    updatedAt: Date.now(),
  };
}

export async function createSessionForAgent(agent: SessionAgent): Promise<Session> {
  const session = createSession();
  session.agent = agent;
  session.title = agent.label;
  await saveSession(session);
  return session;
}

const ICON_BADGES: Record<string, { text: string; color: string }> = {
  claude: { text: "CL", color: "#d97757" },
  codex: { text: "CX", color: "#10a37f" },
  opencode: { text: "OP", color: "#f97316" },
  pi: { text: "PI", color: "#a855f7" },
  omp: { text: "OM", color: "#f59e0b" },
  grok: { text: "GB", color: "#2f6fed" },
  gemini: { text: "GE", color: "#4285f4" },
  cursor: { text: "CU", color: "#4a90d9" },
  antigravity: { text: "AG", color: "#0ea5e9" },
  droid: { text: "DR", color: "#8b5cf6" },
  acp: { text: "AC", color: "#7c4dff" },
  byok: { text: "BY", color: "#2f6fed" },
};

/** 会话开头的 Agent 徽标：按 Agent 名称生成固定颜色与缩写。 */
export function agentBadge(agent: SessionAgent | null): { text: string; color: string } {
  const label = agent?.label ?? "";
  const key = label.toLowerCase();
  const known: { match: RegExp; text: string; color: string }[] = [
    { match: /claude/, text: ICON_BADGES.claude.text, color: ICON_BADGES.claude.color },
    { match: /codex|openai/, text: ICON_BADGES.codex.text, color: ICON_BADGES.codex.color },
    { match: /gemini/, text: ICON_BADGES.gemini.text, color: ICON_BADGES.gemini.color },
    { match: /copilot/, text: "GH", color: "#6e40c9" },
    { match: /opencode/, text: ICON_BADGES.opencode.text, color: ICON_BADGES.opencode.color },
    { match: /junie/, text: "JU", color: "#fe315d" },
    { match: /antigravity/, text: ICON_BADGES.antigravity.text, color: ICON_BADGES.antigravity.color },
    { match: /zed/, text: "ZD", color: "#4a90d9" },
    { match: /air|jetbrains/, text: "JB", color: "#fe315d" },
    { match: /\bpi\b|pi-agent/, text: ICON_BADGES.pi.text, color: ICON_BADGES.pi.color },
    { match: /omp/, text: ICON_BADGES.omp.text, color: ICON_BADGES.omp.color },
    { match: /grok/, text: ICON_BADGES.grok.text, color: ICON_BADGES.grok.color },
  ];
  for (const item of known) {
    if (item.match.test(key)) return { text: item.text, color: item.color };
  }
  const letters = label.replace(/[^A-Za-z0-9]/g, "").slice(0, 2).toUpperCase();
  return {
    text: letters || (agent?.kind === "acp" ? "AC" : "BY"),
    color: agent?.kind === "acp" ? "#7c4dff" : "#2f6fed",
  };
}

export function badgeForAgentInfo(info: RemoteAgentInfo): { text: string; color: string } {
  const known = ICON_BADGES[info.iconKey.toLowerCase()];
  if (known) return known;
  return agentBadge({ kind: "acp", id: info.id, label: info.label });
}

export function sessionBadge(session: Session): { text: string; color: string } {
  if (session.remoteAgent) return badgeForAgentInfo(session.remoteAgent);
  return agentBadge(session.agent);
}

export function sessionTitle(messages: ChatMessage[]): string {
  const first = messages.find((message) => message.role === "user");
  const text = first?.content.trim().replace(/\s+/g, " ") ?? "";
  return text.length > 28 ? `${text.slice(0, 28)}…` : text || "新会话";
}

export interface SessionGroup {
  key: string;
  label: string;
  category: string;
  badge: { text: string; color: string };
  agent: SessionAgent | null;
  sessions: Session[];
}

const GROUP_ORDER = ["claude", "codex", "opencode", "pi", "omp", "grok build"];

function groupOrder(label: string): number {
  const key = label.toLowerCase();
  for (let index = 0; index < GROUP_ORDER.length; index += 1) {
    const token = GROUP_ORDER[index];
    if (token === "pi" ? /\bpi\b/.test(key) : key.includes(token)) return index;
  }
  return GROUP_ORDER.length;
}

function iconKeyForLabel(label: string): string {
  const key = label.toLowerCase();
  if (key.includes("claude")) return "claude";
  if (key.includes("codex") || key.includes("openai")) return "codex";
  if (key.includes("opencode")) return "opencode";
  if (key.includes("gemini")) return "gemini";
  if (key.includes("cursor")) return "cursor";
  if (key.includes("antigravity")) return "antigravity";
  if (/\bpi\b/.test(key)) return "pi";
  if (key.includes("omp")) return "omp";
  if (key.includes("grok")) return "grok";
  return "acp";
}

function acpGroupKey(label: string): string {
  return `acp:${label.trim().toLowerCase()}`;
}

function sessionGroupKey(session: Session): string {
  if (session.agent?.kind === "byok") return "byok";
  if (session.agent?.kind === "acp") return acpGroupKey(session.agent.label);
  if (session.remoteAgent?.id === "acp") return acpGroupKey(session.remoteAgent.label);
  if (session.remoteAgent) return session.remoteAgent.id;
  return "none";
}

export function groupSessions(sessions: Session[], serverGroups: RemoteSessionGroup[] = []): SessionGroup[] {
  const server = new Map<string, { order: number; group: RemoteSessionGroup }>();
  serverGroups.forEach((group, order) => {
    const key = group.agent.id === "acp" ? acpGroupKey(group.agent.label) : group.agent.id;
    if (!server.has(key)) server.set(key, { order, group });
  });

  const groups = new Map<string, SessionGroup>();
  for (const session of sessions) {
    const key = sessionGroupKey(session);
    const known = server.get(key)?.group;
    const fallback = session.agent;
    const label = known?.agent.label
      ?? session.remoteAgent?.label
      ?? (fallback?.kind === "byok" ? "Agent Control" : fallback?.label ?? "");
    const iconKey = known?.agent.iconKey
      ?? session.remoteAgent?.iconKey
      ?? (fallback?.kind === "byok" ? "grok" : fallback?.kind === "acp" ? iconKeyForLabel(fallback.label) : "agent");
    const category = known?.agent.category ?? session.remoteAgent?.category ?? (fallback ? "cli" : "");
    let badge = badgeForAgentInfo({
      id: key,
      label,
      iconKey,
      category,
    });
    if (key === "none") badge = agentBadge(null);
    const group = groups.get(key) ?? {
      key,
      label,
      category,
      badge,
      agent: fallback ?? null,
      sessions: [],
    };
    group.sessions.push(session);
    groups.set(key, group);
  }

  for (const group of groups.values()) {
    group.sessions.sort((left, right) => right.updatedAt - left.updatedAt);
  }
  const orderOf = (group: SessionGroup): number => {
    const known = server.get(group.key);
    return known ? known.order : 1000 + groupOrder(group.label);
  };
  return [...groups.values()].sort((left, right) => {
    const rank = orderOf(left) - orderOf(right);
    if (rank !== 0) return rank;
    const latest = (right.sessions[0]?.updatedAt ?? 0) - (left.sessions[0]?.updatedAt ?? 0);
    if (latest !== 0) return latest;
    return left.label.localeCompare(right.label);
  });
}
