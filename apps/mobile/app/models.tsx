// 模型列表：展示 BYOK 模型；进入时若连接已断开则用记忆的配对自动重连。
import { useCallback, useEffect, useState } from "react";
import { FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import { router } from "expo-router";
import { connect, connected, disconnect, request } from "../lib/gateway";
import { buildPairingUrl, clearPairing, loadPairing } from "../lib/pairing";
import { useT } from "../lib/i18n";

interface ModelInfo {
  model_hash: string;
  display_name: string;
  model_id?: string;
  type?: string;
}

export default function ModelsScreen() {
  const t = useT();
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const data = await request("models");
      setModels(Array.isArray(data) ? (data as ModelInfo[]) : []);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }, []);

  useEffect(() => {
    void (async () => {
      if (!connected()) {
        const saved = await loadPairing();
        if (!saved) {
          router.replace("/");
          return;
        }
        try {
          await connect(buildPairingUrl(saved));
        } catch (cause) {
          setError(cause instanceof Error ? cause.message : String(cause));
          return;
        }
      }
      await load();
    })();
  }, [load]);

  const unpair = async () => {
    await clearPairing();
    disconnect();
    router.replace("/");
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Text style={styles.title}>{t("模型")}</Text>
        <Pressable onPress={() => void unpair()}>
          <Text style={styles.disconnect}>{t("解除配对")}</Text>
        </Pressable>
      </View>
      {error && <Text style={styles.error}>{t(error)}</Text>}
      <FlatList
        data={models}
        keyExtractor={(item) => item.model_hash}
        renderItem={({ item }) => (
          <View style={styles.item}>
            <Text style={styles.name}>{item.display_name}</Text>
            <Text style={styles.type}>{item.type ?? "openai"}</Text>
          </View>
        )}
        ListEmptyComponent={!error ? <Text style={styles.empty}>{t("暂无模型")}</Text> : null}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414", padding: 16, paddingTop: 48 },
  header: { flexDirection: "row", justifyContent: "space-between", alignItems: "center", marginBottom: 12 },
  title: { color: "#fff", fontSize: 24, fontWeight: "700" },
  disconnect: { color: "#2f6fed", fontSize: 14 },
  item: {
    backgroundColor: "#1e1e1e",
    borderRadius: 10,
    padding: 14,
    marginBottom: 8,
  },
  name: { color: "#fff", fontSize: 15, fontWeight: "600" },
  type: { color: "#777", fontSize: 12, marginTop: 2 },
  empty: { color: "#666", textAlign: "center", marginTop: 32 },
  error: { color: "#ff6b6b", fontSize: 13, marginBottom: 8 },
});
