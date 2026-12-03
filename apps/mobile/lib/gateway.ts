// 与桌面 BYOK 网关的 WebSocket RPC 客户端。
// 协议：文本帧 JSON，请求 {type, id?}，响应 {type, id?, data?}。

export interface PairingInfo {
  token: string;
  ip: string;
  port: number;
  ws_url: string;
}

let nextId = 1;
let socket: WebSocket | null = null;

export function parsePairingUrl(url: string): { host: string; token: string } | null {
  const match = /^ws:\/\/([^/]+)\/[^?]*\?token=(.+)$/.exec(url.trim());
  if (!match) return null;
  return { host: match[1], token: match[2] };
}

export function buildPairingUrl(host: string, token: string): string {
  return `ws://${host}/__byok-api__/api/mobile/ws?token=${token}`;
}

export type GatewayListener = (message: { type: string; data?: unknown }) => void;

export function connect(url: string, onOpen: () => void, onError: (error: string) => void): void {
  disconnect();
  socket = new WebSocket(url);
  socket.onopen = onOpen;
  socket.onerror = () => onError("无法连接到桌面端，请检查地址与配对码");
  socket.onclose = () => {
    socket = null;
  };
}

export function disconnect(): void {
  socket?.close();
  socket = null;
}

export function connected(): boolean {
  return socket !== null && socket.readyState === WebSocket.OPEN;
}

export function request(type: string, onReply: (data: unknown, error?: string) => void): void {
  if (!socket || socket.readyState !== WebSocket.OPEN) {
    onReply(null, "未连接到桌面端");
    return;
  }
  const id = nextId++;
  const listener: GatewayListener = (message) => {
    if (message.type === "error") {
      onReply(null, String(message.data));
    } else {
      onReply(message.data);
    }
  };
  const original = onMessage;
  onMessage = (message) => {
    if (message.type === type) {
      onMessage = original;
      listener(message);
    } else {
      original(message);
    }
  };
  socket.send(JSON.stringify({ type, id }));
}

let onMessage: GatewayListener = () => {};

export function setMessageListener(listener: GatewayListener): void {
  onMessage = listener;
}

// 全局消息分发：request 的响应通过 type 匹配，主动推送交给 setMessageListener。
if (typeof globalThis !== "undefined") {
  (globalThis as { __byokDispatch?: (data: string) => void }).__byokDispatch = (data: string) => {
    try {
      const message = JSON.parse(data) as { type: string; data?: unknown };
      onMessage(message);
    } catch {
      // 忽略非 JSON 帧
    }
  };
}
