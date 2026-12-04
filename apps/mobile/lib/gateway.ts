// 与桌面 BYOK 网关的 WebSocket RPC 客户端。
// 协议：文本帧 JSON，请求 {type, id, data?}，响应同 id；无 id 的帧是服务端推送。

export interface Reply {
  type: string;
  id?: number;
  data?: unknown;
}

type Pending = {
  resolve: (data: unknown) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
};

const REQUEST_TIMEOUT_MS = 15000;

let nextID = 1;
let socket: WebSocket | null = null;
const pending = new Map<number, Pending>();
const streams = new Map<number, (reply: Reply) => void>();
const eventListeners = new Set<(reply: Reply) => void>();

function dispatch(raw: string) {
  let reply: Reply;
  try {
    reply = JSON.parse(raw) as Reply;
  } catch {
    return;
  }
  if (typeof reply?.type !== "string") return;
  if (typeof reply.id === "number") {
    const stream = streams.get(reply.id);
    if (stream) {
      if (reply.type === "chat_done" || reply.type === "error") streams.delete(reply.id);
      stream(reply);
      return;
    }
    const waiting = pending.get(reply.id);
    if (!waiting) return;
    pending.delete(reply.id);
    clearTimeout(waiting.timer);
    if (reply.type === "error") {
      waiting.reject(new Error(String(reply.data ?? "桌面端返回错误")));
    } else {
      waiting.resolve(reply.data);
    }
    return;
  }
  for (const listener of eventListeners) listener(reply);
}

function failAll(error: Error) {
  for (const [id, waiting] of pending) {
    clearTimeout(waiting.timer);
    waiting.reject(error);
    pending.delete(id);
  }
  for (const [id, stream] of streams) {
    stream({ type: "error", data: error.message });
    streams.delete(id);
  }
}

export function connect(url: string): Promise<void> {
  disconnect();
  return new Promise((resolve, reject) => {
    const opening = new WebSocket(url);
    socket = opening;
    let settled = false;
    const fail = (message: string) => {
      if (settled) return;
      settled = true;
      reject(new Error(message));
    };
    opening.onopen = () => {
      if (settled) return;
      settled = true;
      resolve();
    };
    opening.onmessage = (event) => {
      if (typeof event.data === "string") dispatch(event.data);
    };
    opening.onerror = () => fail("无法连接到电脑，请确认手机和电脑在同一网络");
    opening.onclose = () => {
      if (socket === opening) socket = null;
      fail("电脑端拒绝了连接，请重新扫码配对");
      failAll(new Error("与电脑的连接已断开"));
    };
  });
}

export function disconnect(): void {
  const closing = socket;
  socket = null;
  failAll(new Error("已断开连接"));
  if (closing) {
    closing.onopen = null;
    closing.onmessage = null;
    closing.onerror = null;
    closing.onclose = null;
    closing.close();
  }
}

export function connected(): boolean {
  return socket !== null && socket.readyState === WebSocket.OPEN;
}

export function request(type: string, data?: unknown, timeoutMs = REQUEST_TIMEOUT_MS): Promise<unknown> {
  const active = socket;
  if (!active || active.readyState !== WebSocket.OPEN) {
    return Promise.reject(new Error("尚未连接到电脑"));
  }
  const id = nextID++;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error("电脑没有响应，请稍后重试"));
    }, timeoutMs);
    pending.set(id, { resolve, reject, timer });
    active.send(JSON.stringify(data === undefined ? { type, id } : { type, id, data }));
  });
}

export function onEvent(listener: (reply: Reply) => void): () => void {
  eventListeners.add(listener);
  return () => {
    eventListeners.delete(listener);
  };
}

export interface ChatMessage {
  role: "user" | "assistant";
  content: string;
}

export interface ChatHandlers {
  onDelta?: (text: string) => void;
  onThinking?: (text: string) => void;
  onToolStart?: (name: string) => void;
  onDone?: (reason: string) => void;
  onError?: (message: string) => void;
}

/// 流式对话：每帧带同一个 id，done/error 时结束。
export function streamChat(model: string, messages: ChatMessage[], handlers: ChatHandlers): () => void {
  const active = socket;
  if (!active || active.readyState !== WebSocket.OPEN) {
    handlers.onError?.("尚未连接到电脑");
    return () => undefined;
  }
  const id = nextID++;
  streams.set(id, (reply) => {
    const data = (reply.data ?? {}) as Record<string, unknown>;
    switch (reply.type) {
      case "chat_delta":
        handlers.onDelta?.(String(data.text ?? ""));
        break;
      case "chat_thinking":
        handlers.onThinking?.(String(data.text ?? ""));
        break;
      case "chat_tool_start":
        handlers.onToolStart?.(String(data.name ?? "tool"));
        break;
      case "chat_done":
        handlers.onDone?.(String(data.reason ?? "end_turn"));
        break;
      case "error":
        handlers.onError?.(String(reply.data ?? "桌面端返回错误"));
        break;
      default:
        break;
    }
  });
  active.send(JSON.stringify({ type: "chat", id, data: { model, messages } }));
  return () => {
    if (!streams.delete(id)) return;
    if (socket && socket.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ type: "chat_cancel", id }));
    }
  };
}

export interface GrokSessionInfo {
  conversationId: string;
  runId: string;
  title: string;
  startedAtMs: number;
  lastActivityMs: number;
}

export interface GrokLiveUpdate {
  kind: string;
  conversationId: string;
  text?: string;
  messageId?: string;
  callId?: string;
  name?: string;
  phase?: string;
  status?: string;
}

export async function grokSessions(): Promise<GrokSessionInfo[]> {
  const payload = (await request("grok_sessions")) as { sessions?: unknown } | undefined;
  if (!payload || !Array.isArray(payload.sessions)) {
    throw new Error("桌面端返回了无法识别的实时会话列表");
  }
  const sessions: GrokSessionInfo[] = [];
  for (const raw of payload.sessions) {
    if (!raw || typeof raw !== "object") continue;
    const item = raw as Record<string, unknown>;
    const conversationId = typeof item.conversationId === "string" ? item.conversationId : "";
    const lastActivityMs = typeof item.lastActivityMs === "number" ? item.lastActivityMs : null;
    if (!conversationId || lastActivityMs === null) continue;
    sessions.push({
      conversationId,
      runId: typeof item.runId === "string" ? item.runId : "",
      title: typeof item.title === "string" ? item.title : "",
      startedAtMs: typeof item.startedAtMs === "number" ? item.startedAtMs : 0,
      lastActivityMs,
    });
  }
  return sessions.sort((left, right) => right.lastActivityMs - left.lastActivityMs);
}

export async function grokSubscribe(conversationId: string): Promise<void> {
  await request("grok_subscribe", { conversationId }, 30000);
}

export async function grokUnsubscribe(conversationId: string): Promise<void> {
  await request("grok_unsubscribe", { conversationId }, 30000);
}

export async function grokSend(conversationId: string, text: string): Promise<string> {
  const payload = (await request("grok_send", { conversationId, text }, 30000)) as { messageId?: unknown } | undefined;
  if (!payload || typeof payload.messageId !== "string" || !payload.messageId) {
    throw new Error("桌面端没有返回消息 ID");
  }
  return payload.messageId;
}
