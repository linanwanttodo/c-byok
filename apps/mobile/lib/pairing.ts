// 配对凭证：二维码里是桌面端生成的 ws 地址，扫码后记住主机与配对码，
// 以后启动直接重连，无需再次扫码。凭证存放在系统安全存储中。
import * as SecureStore from "expo-secure-store";

export interface Pairing {
  host: string;
  token: string;
}

const STORAGE_KEY = "grok-build-pairing";

export function parsePairingUrl(raw: string): Pairing | null {
  const match = /^ws:\/\/([^/]+)\/[^?]*\?token=(.+)$/.exec(raw.trim());
  if (!match) return null;
  const token = decodeURIComponent(match[2]);
  if (!token) return null;
  return { host: match[1], token };
}

export function buildPairingUrl(pairing: Pairing): string {
  return `ws://${pairing.host}/__byok-api__/api/mobile/ws?token=${encodeURIComponent(pairing.token)}`;
}

export async function savePairing(pairing: Pairing): Promise<void> {
  await SecureStore.setItemAsync(STORAGE_KEY, JSON.stringify(pairing));
}

export async function loadPairing(): Promise<Pairing | null> {
  try {
    const raw = await SecureStore.getItemAsync(STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Pairing;
    return typeof parsed?.host === "string" && typeof parsed?.token === "string"
      ? { host: parsed.host, token: parsed.token }
      : null;
  } catch {
    return null;
  }
}

export async function clearPairing(): Promise<void> {
  try {
    await SecureStore.deleteItemAsync(STORAGE_KEY);
  } catch {
    // 存储不可用时无需处理：内存中的连接已断开。
  }
}
