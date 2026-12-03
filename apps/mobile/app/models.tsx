// 模型列表：从桌面网关拉取 BYOK 模型并展示。
import { useEffect, useState } from "react";
import { FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import { router } from "expo-router";
import { connected, disconnect, request } from "../lib/gateway";

interface ModelInfo {
  model_hash: string;
  display_name: string;
  model_id?: string;
  type?: string;
}

export default function ModelsScreen() {
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!connected()) {
      router.replace("/");
      return;
    }
    request("models", (data, failure) => {
      if (failure) {
        setError(failure);
        return;
      }
      setModels(Array.isArray(data) ? (data as ModelInfo[]) : []);
    });
  }, []);

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Text style={styles.title}>模型</Text>
        <Pressable
          onPress={() => {
            disconnect();
            router.replace("/");
          }}
        >
          <Text style={styles.disconnect}>断开</Text>
        </Pressable>
      </View>
      {error && <Text style={styles.error}>{error}</Text>}
      <FlatList
        data={models}
        keyExtractor={(item) => item.model_hash}
        renderItem={({ item }) => (
          <View style={styles.item}>
            <Text style={styles.name}>{item.display_name}</Text>
            <Text style={styles.type}>{item.type ?? "openai"}</Text>
          </View>
        )}
        ListEmptyComponent={!error ? <Text style={styles.empty}>暂无模型</Text> : null}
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
