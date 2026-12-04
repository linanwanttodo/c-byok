// 语音听写开关：默认开启，用户可在设置中关闭。
import AsyncStorage from "@react-native-async-storage/async-storage";

const STORAGE_KEY = "dictation-enabled";

export async function loadDictationEnabled(): Promise<boolean> {
  try {
    const raw = await AsyncStorage.getItem(STORAGE_KEY);
    return raw === null ? true : raw === "1";
  } catch {
    return true;
  }
}

export async function saveDictationEnabled(enabled: boolean): Promise<void> {
  try {
    await AsyncStorage.setItem(STORAGE_KEY, enabled ? "1" : "0");
  } catch {
    // 存储不可用时保留当前会话内的设置。
  }
}
