// 移动端多语言：跟随系统语言，源语言为简体中文。
import { useMemo } from "react";
import { useLocales } from "expo-localization";

export type Locale = "zh-CN" | "en-US" | "pt-BR" | "ru-RU";

const enUS: Record<string, string> = {
  "上次连接 {host}": "Last connected to {host}",
  "连接到电脑上的 BYOK 服务": "Connect to the BYOK service on your computer",
  "重新连接": "Reconnect",
  "扫码连接": "Scan to connect",
  "手动输入主机与配对码": "Enter host and pairing code manually",
  "收起手动输入": "Hide manual entry",
  "主机地址，如 192.168.43.100:13294": "Host, e.g. 192.168.43.100:13294",
  "配对码（桌面端「移动端」页可见）": "Pairing code (shown on the desktop Mobile page)",
  "连接": "Connect",
  "请填写主机地址与配对码": "Enter the host and pairing code",
  "在桌面端侧边栏打开「移动端」页扫码。扫一次后手机会记住这台电脑，下次自动连接。":
    "Open the Mobile page in the desktop sidebar and scan. The phone remembers this computer and reconnects automatically next time.",
  "无法连接到电脑，请确认手机和电脑在同一网络":
    "Cannot reach the computer. Make sure both are on the same network.",
  "电脑端拒绝了连接，请重新扫码配对": "The computer rejected the connection. Scan the pairing code again.",
  "与电脑的连接已断开": "The connection to the computer was lost.",
  "尚未连接到电脑": "Not connected to the computer yet.",
  "电脑没有响应，请稍后重试": "The computer did not respond. Try again shortly.",
  "已断开连接": "Disconnected.",
  "桌面端返回错误": "The computer returned an error.",
  "需要相机权限": "Camera permission required",
  "用相机扫描电脑上的配对二维码，画面不会保存或上传。":
    "The camera scans the pairing QR code on your computer. Nothing is saved or uploaded.",
  "允许使用相机": "Allow camera",
  "返回": "Back",
  "将电脑端「移动端」页的二维码放入框内": "Place the QR code from the desktop Mobile page inside the frame",
  "取消": "Cancel",
  "这不是 Grok Build 的配对码，请扫描电脑端「移动端」页的二维码":
    "This is not a Grok Build pairing code. Scan the QR code on the desktop Mobile page.",
  "模型": "Models",
  "解除配对": "Unpair",
  "暂无模型": "No models yet",
  "新会话": "New chat",
  "还没有会话": "No chats yet",
  "设置": "Settings",
  "未选择 Agent": "No agent selected",
  "开始一个会话": "Start a chat",
  "可选用本机 BYOK 模型，或连接桌面端检测到的 ACP Agent。": "Use a local BYOK model, or an ACP agent detected on your computer.",
  "新建会话": "New chat",
  "选择会话 Agent": "Choose the chat agent",
  "本机 BYOK 模型": "Local BYOK models",
  "桌面端还没有配置模型": "No models configured on the computer yet",
  "桌面端没有检测到 ACP Agent": "No ACP agents detected on the computer",
  "发消息…": "Message…",
  "发送": "Send",
  "停止": "Stop",
  "发送一条消息开始对话，回复会实时显示。": "Send a message to start; replies stream in real time.",
  "Agent 没有返回会话 ID": "The agent did not return a session ID",
  "电脑": "Computer",
  "未配对": "Not paired",
  "界面语言": "Language",
  "跟随系统": "System",
  "不可用": "unavailable",
  "终端": "Terminal",
  "终端已结束": "Terminal exited",
  "输入命令…": "Type a command…",
  "运行": "Run",
};

const ptBR: Record<string, string> = {
  "上次连接 {host}": "Última conexão com {host}",
  "连接到电脑上的 BYOK 服务": "Conecte-se ao serviço BYOK no seu computador",
  "重新连接": "Reconectar",
  "扫码连接": "Conectar por QR code",
  "手动输入主机与配对码": "Inserir host e código manualmente",
  "收起手动输入": "Ocultar entrada manual",
  "主机地址，如 192.168.43.100:13294": "Host, ex.: 192.168.43.100:13294",
  "配对码（桌面端「移动端」页可见）": "Código de pareamento (visível na página Móvel do desktop)",
  "连接": "Conectar",
  "请填写主机地址与配对码": "Informe o host e o código de pareamento",
  "在桌面端侧边栏打开「移动端」页扫码。扫一次后手机会记住这台电脑，下次自动连接。":
    "Abra a página Móvel na barra lateral do desktop e escaneie. O celular lembra deste computador e reconecta automaticamente.",
  "无法连接到电脑，请确认手机和电脑在同一网络":
    "Não foi possível alcançar o computador. Verifique se ambos estão na mesma rede.",
  "电脑端拒绝了连接，请重新扫码配对": "O computador recusou a conexão. Escaneie o código novamente.",
  "与电脑的连接已断开": "A conexão com o computador foi perdida.",
  "尚未连接到电脑": "Ainda não conectado ao computador.",
  "电脑没有响应，请稍后重试": "O computador não respondeu. Tente novamente em instantes.",
  "已断开连接": "Desconectado.",
  "桌面端返回错误": "O computador retornou um erro.",
  "需要相机权限": "Permissão de câmera necessária",
  "用相机扫描电脑上的配对二维码，画面不会保存或上传。":
    "A câmera lê o QR code de pareamento no computador. Nada é salvo ou enviado.",
  "允许使用相机": "Permitir câmera",
  "返回": "Voltar",
  "将电脑端「移动端」页的二维码放入框内": "Posicione o QR code da página Móvel do desktop dentro da moldura",
  "取消": "Cancelar",
  "这不是 Grok Build 的配对码，请扫描电脑端「移动端」页的二维码":
    "Este não é um código de pareamento do Grok Build. Escaneie o QR code da página Móvel do desktop.",
  "模型": "Modelos",
  "解除配对": "Desparear",
  "暂无模型": "Nenhum modelo ainda",
  "新会话": "Nova conversa",
  "还没有会话": "Nenhuma conversa ainda",
  "设置": "Ajustes",
  "未选择 Agent": "Nenhum agente selecionado",
  "开始一个会话": "Comece uma conversa",
  "可选用本机 BYOK 模型，或连接桌面端检测到的 ACP Agent。": "Use um modelo BYOK local ou um agente ACP detectado no computador.",
  "新建会话": "Nova conversa",
  "选择会话 Agent": "Escolha o agente da conversa",
  "本机 BYOK 模型": "Modelos BYOK locais",
  "桌面端还没有配置模型": "Nenhum modelo configurado no computador ainda",
  "桌面端没有检测到 ACP Agent": "Nenhum agente ACP detectado no computador",
  "发消息…": "Mensagem…",
  "发送": "Enviar",
  "停止": "Parar",
  "发送一条消息开始对话，回复会实时显示。": "Envie uma mensagem para começar; as respostas chegam em tempo real.",
  "Agent 没有返回会话 ID": "O agente não retornou um ID de sessão",
  "电脑": "Computador",
  "未配对": "Não pareado",
  "界面语言": "Idioma",
  "跟随系统": "Sistema",
  "不可用": "indisponível",
  "终端": "Terminal",
  "终端已结束": "Terminal encerrado",
  "输入命令…": "Digite um comando…",
  "运行": "Executar",
};

const ruRU: Record<string, string> = {
  "上次连接 {host}": "Последнее подключение: {host}",
  "连接到电脑上的 BYOK 服务": "Подключитесь к сервису BYOK на компьютере",
  "重新连接": "Подключиться снова",
  "扫码连接": "Подключиться по QR-коду",
  "手动输入主机与配对码": "Ввести хост и код вручную",
  "收起手动输入": "Скрыть ручной ввод",
  "主机地址，如 192.168.43.100:13294": "Хост, например 192.168.43.100:13294",
  "配对码（桌面端「移动端」页可见）": "Код сопряжения (на странице «Мобильные» в приложении)",
  "连接": "Подключиться",
  "请填写主机地址与配对码": "Введите хост и код сопряжения",
  "在桌面端侧边栏打开「移动端」页扫码。扫一次后手机会记住这台电脑，下次自动连接。":
    "Откройте страницу «Мобильные» на компьютере и отсканируйте код. Телефон запомнит компьютер и будет подключаться сам.",
  "无法连接到电脑，请确认手机和电脑在同一网络":
    "Не удаётся связаться с компьютером. Убедитесь, что оба устройства в одной сети.",
  "电脑端拒绝了连接，请重新扫码配对": "Компьютер отклонил подключение. Отсканируйте код заново.",
  "与电脑的连接已断开": "Соединение с компьютером потеряно.",
  "尚未连接到电脑": "Нет подключения к компьютеру.",
  "电脑没有响应，请稍后重试": "Компьютер не ответил. Повторите попытку позже.",
  "已断开连接": "Отключено.",
  "桌面端返回错误": "Компьютер вернул ошибку.",
  "需要相机权限": "Нужен доступ к камере",
  "用相机扫描电脑上的配对二维码，画面不会保存或上传。":
    "Камера считывает QR-код сопряжения на компьютере. Ничего не сохраняется и не отправляется.",
  "允许使用相机": "Разрешить камеру",
  "返回": "Назад",
  "将电脑端「移动端」页的二维码放入框内": "Поместите QR-код со страницы «Мобильные» в рамку",
  "取消": "Отмена",
  "这不是 Grok Build 的配对码，请扫描电脑端「移动端」页的二维码":
    "Это не код сопряжения Grok Build. Отсканируйте QR-код со страницы «Мобильные».",
  "模型": "Модели",
  "解除配对": "Отвязать",
  "暂无模型": "Моделей пока нет",
  "新会话": "Новый чат",
  "还没有会话": "Чатов пока нет",
  "设置": "Настройки",
  "未选择 Agent": "Агент не выбран",
  "开始一个会话": "Начните чат",
  "可选用本机 BYOK 模型，或连接桌面端检测到的 ACP Agent。": "Используйте локальную модель BYOK или агента ACP, найденного на компьютере.",
  "新建会话": "Новый чат",
  "选择会话 Agent": "Выберите агента чата",
  "本机 BYOK 模型": "Локальные модели BYOK",
  "桌面端还没有配置模型": "На компьютере ещё нет моделей",
  "桌面端没有检测到 ACP Agent": "На компьютере не найдено агентов ACP",
  "发消息…": "Сообщение…",
  "发送": "Отправить",
  "停止": "Остановить",
  "发送一条消息开始对话，回复会实时显示。": "Отправьте сообщение, чтобы начать; ответы приходят в реальном времени.",
  "Agent 没有返回会话 ID": "Агент не вернул идентификатор сессии",
  "电脑": "Компьютер",
  "未配对": "Не сопряжено",
  "界面语言": "Язык",
  "跟随系统": "Системный",
  "不可用": "недоступно",
  "终端": "Терминал",
  "终端已结束": "Терминал завершён",
  "输入命令…": "Введите команду…",
  "运行": "Выполнить",
};

const localeMessages: Record<Locale, Record<string, string>> = {
  "zh-CN": {},
  "en-US": enUS,
  "pt-BR": ptBR,
  "ru-RU": ruRU,
};

export function resolveLocale(languageTag: string | undefined): Locale {
  const tag = (languageTag ?? "").toLowerCase();
  if (tag.startsWith("zh")) return "zh-CN";
  if (tag.startsWith("pt")) return "pt-BR";
  if (tag.startsWith("ru")) return "ru-RU";
  return "en-US";
}

export type Translator = (source: string, params?: Record<string, string | number>) => string;

function translate(locale: Locale, source: string, params?: Record<string, string | number>): string {
  const translated = localeMessages[locale][source] ?? source;
  if (!params) return translated;
  return translated.replace(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (_match, name: string) => String(params[name] ?? ""));
}

export function useT(): Translator {
  const locales = useLocales();
  const locale = resolveLocale(locales[0]?.languageTag);
  return useMemo(() => (source: string, params?: Record<string, string | number>) => translate(locale, source, params), [locale]);
}
