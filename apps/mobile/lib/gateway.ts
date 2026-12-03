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

export function request(type: string, data?: unknown): Promise<unknown> {
  const active = socket;
  if (!active || active.readyState !== WebSocket.OPEN) {
    return Promise.reject(new Error("尚未连接到电脑"));
  }
  const id = nextID++;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error("电脑没有响应，请稍后重试"));
    }, REQUEST_TIMEOUT_MS);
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
