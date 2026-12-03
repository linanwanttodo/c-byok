// 桌面终端：PTY 输出按十六进制帧到达，这里解码成可渲染文本。
import { onEvent, request } from "./gateway";

export interface TerminalHandlers {
  onOutput: (text: string) => void;
  onExit: () => void;
}

export interface TerminalHandle {
  id: number;
  write: (data: string) => void;
  resize: (cols: number, rows: number) => void;
  close: () => void;
}

function hexToText(hex: string): string {
  const bytes: number[] = [];
  for (let index = 0; index + 1 < hex.length; index += 2) {
    bytes.push(Number.parseInt(hex.slice(index, index + 2), 16));
  }
  let output = "";
  for (let index = 0; index < bytes.length; ) {
    const byte = bytes[index++];
    if (byte < 0x80) {
      output += String.fromCharCode(byte);
    } else if (byte < 0xe0) {
      output += String.fromCharCode(((byte & 0x1f) << 6) | (bytes[index++] & 0x3f));
    } else if (byte < 0xf0) {
      output += String.fromCharCode(
        ((byte & 0x0f) << 12) | ((bytes[index++] & 0x3f) << 6) | (bytes[index++] & 0x3f),
      );
    } else {
      const point =
        ((byte & 0x07) << 18) |
        ((bytes[index++] & 0x3f) << 12) |
        ((bytes[index++] & 0x3f) << 6) |
        (bytes[index++] & 0x3f);
      output += String.fromCodePoint(point);
    }
  }
  return output;
}

/** 去掉 ANSI 转义并应用回车/退格，得到可直接显示的文本。 */
export function applyTerminalOutput(current: string, chunk: string): string {
  const stripped = chunk
    .replace(/\x1b\][^\x07]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "")
    .replace(/\x1b[@-Z\\-_]/g, "");
  const lines = current.split("\n");
  for (const char of stripped) {
    if (char === "\n") {
      lines.push("");
    } else if (char === "\r") {
      lines[lines.length - 1] = "";
    } else if (char === "\b") {
      lines[lines.length - 1] = lines[lines.length - 1].slice(0, -1);
    } else {
      lines[lines.length - 1] += char;
    }
  }
  return (lines.length > 600 ? lines.slice(-600) : lines).join("\n");
}

export async function openTerminal(
  cols: number,
  rows: number,
  handlers: TerminalHandlers,
): Promise<TerminalHandle> {
  const opened = (await request("terminal_open", { cols, rows })) as { terminal_id: number };
  const id = opened.terminal_id;
  const unsubscribe = onEvent((reply) => {
    const data = (reply.data ?? {}) as Record<string, unknown>;
    if (data.terminal_id !== id) return;
    if (reply.type === "terminal_output") {
      handlers.onOutput(hexToText(String(data.data ?? "")));
    } else if (reply.type === "terminal_exit") {
      handlers.onExit();
    }
  });
  return {
    id,
    write: (data: string) => {
      void request("terminal_input", { terminal_id: id, data }).catch(() => undefined);
    },
    resize: (nextCols: number, nextRows: number) => {
      void request("terminal_resize", { terminal_id: id, cols: nextCols, rows: nextRows }).catch(
        () => undefined,
      );
    },
    close: () => {
      unsubscribe();
      void request("terminal_close", { terminal_id: id }).catch(() => undefined);
    },
  };
}
