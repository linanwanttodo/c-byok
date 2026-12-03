// 本地会话存储：一个会话绑定一个 Agent（BYOK 模型或 ACP Agent）。
import AsyncStorage from "@react-native-async-storage/async-storage";
import type { ChatMessage } from "./gateway";

export type SessionAgent =
  | { kind: "byok"; model: string; label: string }
  | { kind: "acp"; id: string; label: string };

export interface Session {
  id: string;
  title: string;
  agent: SessionAgent | null;
  messages: ChatMessage[];
  updatedAt: number;
}

const STORAGE_KEY = "grok-build-sessions";

function isSession(value: unknown): value is Session {
  const session = value as Session | null;
  return (
    typeof session?.id === "string" &&
    typeof session.title === "string" &&
    Array.isArray(session.messages) &&
    typeof session.updatedAt === "number"
  );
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
}

export async function deleteSession(id: string): Promise<void> {
  const sessions = await loadSessions();
  await AsyncStorage.setItem(
    STORAGE_KEY,
    JSON.stringify(sessions.filter((session) => session.id !== id)),
  );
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

export function sessionTitle(messages: ChatMessage[]): string {
  const first = messages.find((message) => message.role === "user");
  const text = first?.content.trim().replace(/\s+/g, " ") ?? "";
  return text.length > 28 ? `${text.slice(0, 28)}…` : text || "新会话";
}
