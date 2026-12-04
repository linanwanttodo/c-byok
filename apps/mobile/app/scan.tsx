// 扫码配对：扫描桌面端「移动端」页的二维码，验证成功后记住凭证。
import { useRef, useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from "react-native";
import { router } from "expo-router";
import { CameraView, useCameraPermissions } from "expo-camera";
import { connect, request } from "../lib/gateway";
import { buildPairingUrl, parsePairingUrl, savePairing } from "../lib/pairing";
import { useT } from "../lib/i18n";

export default function ScanScreen() {
  const t = useT();
  const [permission, requestPermission] = useCameraPermissions();
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const scanned = useRef(false);
  const invalidAt = useRef(0);

  const handleScan = async (data: string) => {
    if (scanned.current || busy || !scanning) return;
    const pairing = parsePairingUrl(data);
    if (!pairing) {
      // 二维码留在取景框里会每一帧都回调；限流避免错误提示闪烁。
      const now = Date.now();
      if (now - invalidAt.current < 1500) return;
      invalidAt.current = now;
      setError(t("这不是 Agent Control 的配对码，请扫描电脑端「移动端」页的二维码"));
      return;
    }
    scanned.current = true;
    setScanning(false);
    setBusy(true);
    setError(null);
    try {
      await connect(buildPairingUrl(pairing));
      await request("ping");
      await savePairing(pairing);
      router.replace("/");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  const rescan = () => {
    scanned.current = false;
    setError(null);
    setScanning(true);
  };

  if (!permission) {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color="#2f6fed" />
      </View>
    );
  }

  if (!permission.granted) {
    return (
      <View style={styles.centered}>
        <Text style={styles.title}>{t("需要相机权限")}</Text>
        <Text style={styles.hint}>{t("用相机扫描电脑上的配对二维码，画面不会保存或上传。")}</Text>
        <Pressable style={styles.button} onPress={() => void requestPermission()}>
          <Text style={styles.buttonText}>{t("允许使用相机")}</Text>
        </Pressable>
        <Pressable onPress={() => router.back()}>
          <Text style={styles.link}>{t("返回")}</Text>
        </Pressable>
      </View>
    );
  }

  return (
    <View style={styles.root}>
      <CameraView
        style={StyleSheet.absoluteFill}
        facing="back"
        barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
        onBarcodeScanned={busy || !scanning ? undefined : (result) => void handleScan(result.data)}
      />
      <View style={styles.overlay} pointerEvents="box-none">
        <View style={styles.frame} />
        <Text style={styles.caption}>{t("将电脑端「移动端」页的二维码放入框内")}</Text>
        {busy && <ActivityIndicator color="#fff" />}
        {error && <Text style={styles.error}>{t(error)}</Text>}
        {!busy && !scanning && (
          <Pressable onPress={rescan}>
            <Text style={styles.retry}>{t("重新扫描")}</Text>
          </Pressable>
        )}
        <Pressable onPress={() => router.back()} disabled={busy}>
          <Text style={styles.cancel}>{t("取消")}</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#000" },
  centered: { flex: 1, backgroundColor: "#141414", padding: 24, justifyContent: "center", gap: 14 },
  title: { color: "#fff", fontSize: 22, fontWeight: "700", textAlign: "center" },
  hint: { color: "#999", fontSize: 14, textAlign: "center", lineHeight: 20 },
  button: {
    backgroundColor: "#2f6fed",
    borderRadius: 10,
    paddingVertical: 14,
    alignItems: "center",
  },
  buttonText: { color: "#fff", fontSize: 16, fontWeight: "600" },
  link: { color: "#2f6fed", fontSize: 14, textAlign: "center", marginTop: 8 },
  overlay: {
    ...StyleSheet.absoluteFillObject,
    alignItems: "center",
    justifyContent: "center",
    gap: 18,
    padding: 32,
  },
  frame: {
    width: 240,
    height: 240,
    borderColor: "#2f6fed",
    borderWidth: 2,
    borderRadius: 16,
    backgroundColor: "transparent",
  },
  caption: { color: "#fff", fontSize: 14, textAlign: "center" },
  error: { color: "#ff6b6b", fontSize: 13, textAlign: "center" },
  retry: { color: "#2f6fed", fontSize: 14, fontWeight: "600" },
  cancel: { color: "#fff", fontSize: 15, marginTop: 8 },
});
