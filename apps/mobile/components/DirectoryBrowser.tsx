// ACP 工作目录浏览：fs_browse 不可用时显示错误，并允许手动输入路径。
import { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { browseDirectories, desktopHome, type DirectoryListing } from "../lib/fs";
import { useT } from "../lib/i18n";

interface Props {
  agentLabel: string;
  onBack: () => void;
  onSelect: (path: string) => void;
}

export default function DirectoryBrowser({ agentLabel, onBack, onSelect }: Props) {
  const t = useT();
  const [path, setPath] = useState("");
  const [listing, setListing] = useState<DirectoryListing | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const alive = useRef(true);

  const load = useCallback(async (target: string) => {
    setLoading(true);
    setError(null);
    try {
      const next = await browseDirectories(target);
      if (!alive.current) return;
      setListing(next);
      setPath(next.path);
    } catch (cause) {
      if (!alive.current) return;
      setListing(null);
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (alive.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void (async () => {
      const home = await desktopHome();
      if (!alive.current) return;
      setPath(home);
      await load(home);
    })();
    return () => {
      alive.current = false;
    };
  }, [load]);

  const open = () => {
    const target = path.trim();
    if (target) void load(target);
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Pressable onPress={onBack} hitSlop={8}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <Text style={styles.title}>{t("选择工作目录")}</Text>
        <View style={styles.spacer} />
      </View>
      <Text style={styles.agent}>{agentLabel}</Text>

      <View style={styles.pathRow}>
        <TextInput
          style={styles.pathInput}
          value={path}
          onChangeText={setPath}
          placeholder={t("工作目录绝对路径")}
          placeholderTextColor="#666"
          autoCapitalize="none"
          autoCorrect={false}
          onSubmitEditing={open}
        />
        <Pressable style={styles.open} onPress={open} disabled={loading}>
          <Text style={styles.openText}>{t("打开")}</Text>
        </Pressable>
      </View>

      {error && <Text style={styles.error}>{t(error)}</Text>}

      {loading ? (
        <View style={styles.loading}>
          <ActivityIndicator color="#2f6fed" />
        </View>
      ) : (
        <ScrollView style={styles.list} keyboardShouldPersistTaps="handled">
          {listing?.parent && (
            <Pressable style={styles.row} onPress={() => void load(listing.parent as string)}>
              <Text style={styles.rowText}>..</Text>
            </Pressable>
          )}
          {listing?.entries.map((entry) => (
            <Pressable key={entry.path} style={styles.row} onPress={() => void load(entry.path)}>
              <View style={styles.folder} />
              <Text style={styles.rowText} numberOfLines={1}>{entry.name}</Text>
            </Pressable>
          ))}
          {listing && listing.entries.length === 0 && (
            <Text style={styles.empty}>{t("没有子目录")}</Text>
          )}
        </ScrollView>
      )}

      <Pressable
        style={[styles.confirm, !path.trim() && styles.disabled]}
        onPress={() => onSelect(path.trim())}
        disabled={!path.trim()}
      >
        <Text style={styles.confirmText}>{t("选择此目录")}</Text>
      </Pressable>
    </View>
  );
}

const styles = StyleSheet.create({
  root: {},
  header: { flexDirection: "row", alignItems: "center", marginBottom: 6 },
  back: { color: "#2f6fed", fontSize: 14, width: 48 },
  title: { flex: 1, color: "#fff", fontSize: 16, fontWeight: "600", textAlign: "center" },
  spacer: { width: 48 },
  agent: { color: "#777", fontSize: 12, textAlign: "center", marginBottom: 12 },
  pathRow: { flexDirection: "row", gap: 8 },
  pathInput: {
    flex: 1,
    backgroundColor: "#141414",
    borderRadius: 8,
    paddingHorizontal: 10,
    paddingVertical: 9,
    color: "#fff",
    fontSize: 13,
  },
  open: { backgroundColor: "#1e1e1e", borderRadius: 8, paddingHorizontal: 14, justifyContent: "center" },
  openText: { color: "#2f6fed", fontSize: 13, fontWeight: "600" },
  error: { color: "#ff6b6b", fontSize: 12, marginTop: 10, lineHeight: 17 },
  loading: { paddingVertical: 36, alignItems: "center" },
  list: { flexShrink: 1, maxHeight: 360, marginTop: 10 },
  row: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingVertical: 11,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  folder: { width: 10, height: 10, borderRadius: 2, borderWidth: 1, borderColor: "#2f6fed" },
  rowText: { color: "#eee", fontSize: 14, flexShrink: 1 },
  empty: { color: "#666", fontSize: 12, paddingVertical: 16, textAlign: "center" },
  confirm: {
    backgroundColor: "#2f6fed",
    borderRadius: 10,
    paddingVertical: 13,
    alignItems: "center",
    marginTop: 12,
  },
  confirmText: { color: "#fff", fontSize: 15, fontWeight: "600" },
  disabled: { opacity: 0.4 },
});
