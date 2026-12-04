import { useEffect, useState } from "react";
import QRCode from "qrcode";
import { PageContent } from "../../shell/layout/PageContent";
import { TitledCard } from "../../shared/ui/TitledCard";
import styles from "./MobilePairingPage.module.scss";

interface PairingInfo {
  token: string;
  ip: string;
  port: number;
  ws_url: string;
}

function Steps({ items }: { items: string[] }) {
  return <ol className={styles.steps}>{items.map((item) => <li key={item}>{item}</li>)}</ol>;
}

export function MobilePairingPage() {
  const [info, setInfo] = useState<PairingInfo | null>(null);
  const [qr, setQr] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    fetch("/__byok-api__/api/mobile/pairing-info")
      .then((response) => {
        if (!response.ok) throw new Error(String(response.status));
        return response.json();
      })
      .then((data: PairingInfo) => {
        if (cancelled) return;
        setInfo(data);
        return QRCode.toDataURL(data.ws_url, { width: 240, margin: 1 });
      })
      .then((url) => {
        if (!cancelled && url) setQr(url);
      })
      .catch((cause) => {
        if (!cancelled) setError(String(cause));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const regenerate = async () => {
    setError(null);
    try {
      const response = await fetch("/__byok-api__/api/mobile/pairing-info", { method: "POST" });
      if (!response.ok) throw new Error(String(response.status));
      const data: PairingInfo = await response.json();
      setInfo(data);
      setQr(await QRCode.toDataURL(data.ws_url, { width: 240, margin: 1 }));
    } catch (cause) {
      setError(String(cause));
    }
  };

  const content = <div className={styles.page}>
    <TitledCard title={t("扫码连接")}>
      <div className={styles.layout}>
        <div className={styles.qrBox}>
          {qr ? <img className={styles.qr} src={qr} alt={t("配对二维码")} /> : <div className={styles.placeholder}>{error ? t("配对服务不可用") : t("生成中…")}</div>}
        </div>
        <div className={styles.details}>
          <Steps items={[
            t("手机与电脑连接同一网络（如手机开热点、电脑连热点）"),
            t("打开手机上的 Agent Control App，点「扫码连接」"),
            t("扫描左侧二维码，只需一次；之后手机会记住这台电脑并自动连接"),
            t("也可手动输入下方的主机地址与配对码"),
          ]} />
          {info && <div className={styles.manual}>
            <div className={styles.field}><span className={styles.label}>{t("主机地址")}</span><code>{info.ip}:{info.port}</code></div>
            <div className={styles.field}><span className={styles.label}>{t("配对码")}</span><code>{info.token}</code></div>
          </div>}
        </div>
      </div>
    </TitledCard>
    <TitledCard title={t("说明")} action={<button type="button" className={styles.regenerate} onClick={() => void regenerate()}>{t("重新生成配对码")}</button>}>
      <Steps items={[
        t("配对码与电脑一一对应，仅在局域网内有效，不会上传到任何服务器"),
        t("手机保存配对凭证后无需再次扫码，打开 App 即自动连接"),
        t("如需断开已配对的手机，点击「重新生成配对码」后旧配对码立即失效"),
      ]} />
    </TitledCard>
  </div>;

  return <PageContent title={t("移动端")} sections={[{ key: "mobile", estimatedHeight: 500, content }]} />;
}
