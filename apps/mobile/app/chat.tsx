// 会话页：流式输出；输入卡片带 Agent、ACP 选项、斜杠命令与语音听写。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  FlatList,
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { router, useLocalSearchParams } from "expo-router";
import { useLocales } from "expo-localization";
import { ExpoSpeechRecognitionModule, useSpeechRecognitionEvent } from "expo-speech-recognition";
import { onEvent, request, streamChat } from "../lib/gateway";
import { loadDictationEnabled } from "../lib/dictation";
import {
  createSessionForAgent,
  loadSessions,
  saveSession,
  sessionTitle,
  type Session,
  type SessionAgent,
} from "../lib/sessions";
import {
  isThoughtOption,
  parseCommands,
  parseConfigOptions,
  parseSessionSetup,
  setAcpOption,
  visibleOptions,
  type AcpCommand,
  type AcpOption,
} from "../lib/acp";
import { useT } from "../lib/i18n";
import SessionAgentPicker from "../components/SessionAgentPicker";

interface Message {
  role: "user" | "assistant";
  content: string;
}

interface PaletteCommand {
  name: string;
  description: string;
  inputHint?: string;
  source: "client" | "acp";
}

type AcpSessionAgent = Extract<SessionAgent, { kind: "acp" }>;

function sameAgent(left: SessionAgent | null | undefined, right: SessionAgent | null | undefined): boolean {
  if (!left || !right || left.kind !== right.kind) return false;
  if (left.kind === "byok" && right.kind === "byok") return left.model === right.model;
  if (left.kind === "acp" && right.kind === "acp") return left.id === right.id;
  return false;
}

export default function ChatScreen() {
  const t = useT();
  const params = useLocalSearchParams<{ id: string; initial?: string }>();
  const locales = useLocales();
  const languageTag = locales[0]?.languageTag ?? "en-US";
  const [session, setSession] = useState<Session | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [listening, setListening] = useState(false);
  const [speechError, setSpeechError] = useState<string | null>(null);
  const [dictationEnabled, setDictationEnabled] = useState(true);
  const [speechAvailable] = useState(() => {
    try {
      return ExpoSpeechRecognitionModule.isRecognitionAvailable();
    } catch {
      return false;
    }
  });

  const [acpState, setAcpState] = useState<"idle" | "preparing" | "ready" | "error">("idle");
  const [acpError, setAcpError] = useState<string | null>(null);
  const [configOptions, setConfigOptions] = useState<AcpOption[]>([]);
  const [modeOption, setModeOption] = useState<AcpOption | null>(null);
  const [modelOption, setModelOption] = useState<AcpOption | null>(null);
  const [acpCommands, setAcpCommands] = useState<AcpCommand[]>([]);
  const [agentPicker, setAgentPicker] = useState(false);
  const [configId, setConfigId] = useState<string | null>(null);
  const [configBusy, setConfigBusy] = useState(false);
  const [configError, setConfigError] = useState<string | null>(null);

  const cancelRef = useRef<(() => void) | null>(null);
  const acpSessionRef = useRef<string | null>(null);
  const acpPrepareRef = useRef<Promise<string | null> | null>(null);
  const activeAcpAgent = useRef<string | null>(null);
  const assistantRef = useRef("");
  const acpBaseRef = useRef<Message[] | null>(null);
  const acpTurnDone = useRef(false);
  const turnEpoch = useRef(0);
  const generation = useRef(0);
  const alive = useRef(true);
  const listeningRef = useRef(false);
  const dictationBase = useRef("");

  const setListeningValue = useCallback((value: boolean) => {
    listeningRef.current = value;
    setListening(value);
  }, []);

  useEffect(() => {
    let mounted = true;
    void loadDictationEnabled().then((enabled) => {
      if (mounted) setDictationEnabled(enabled);
    });
    return () => {
      mounted = false;
    };
  }, []);

  useEffect(
    () => () => {
      if (listeningRef.current) ExpoSpeechRecognitionModule.abort();
    },
    [],
  );

  useSpeechRecognitionEvent("result", (event) => {
    const transcript = (event.results[0]?.transcript ?? "").trim();
    if (!transcript) return;
    if (event.isFinal) {
      const base = dictationBase.current.trim();
      dictationBase.current = base ? `${base} ${transcript}` : transcript;
      setDraft(dictationBase.current);
      return;
    }
    const base = dictationBase.current.trim();
    setDraft(base ? `${base} ${transcript}` : transcript);
  });

  useSpeechRecognitionEvent("end", () => setListeningValue(false));

  useSpeechRecognitionEvent("error", (event) => {
    setListeningValue(false);
    setSpeechError(t(event.error === "not-allowed" ? "需要麦克风权限" : "语音识别失败"));
  });

  const toggleListening = async () => {
    if (listeningRef.current) {
      ExpoSpeechRecognitionModule.stop();
      setListeningValue(false);
      return;
    }
    setSpeechError(null);
    try {
      const permission = await ExpoSpeechRecognitionModule.requestPermissionsAsync();
      if (!permission.granted) {
        Alert.alert(t("需要麦克风权限"), t("请在系统设置中允许 Agent Control 使用麦克风。"));
        return;
      }
      dictationBase.current = draft;
      ExpoSpeechRecognitionModule.start({
        lang: languageTag,
        interimResults: true,
        continuous: true,
        maxAlternatives: 1,
        requiresOnDeviceRecognition: false,
      });
      setListeningValue(true);
    } catch (cause) {
      setSpeechError(cause instanceof Error ? cause.message : t("语音识别失败"));
    }
  };

  const persist = useCallback(
    async (next: Message[]) => {
      if (!session) return;
      const updated: Session = {
        ...session,
        messages: next,
        title: sessionTitle(next),
        updatedAt: Date.now(),
      };
      setSession(updated);
      setMessages(next);
      await saveSession(updated);
    },
    [session],
  );

  useEffect(() => {
    alive.current = true;
    generation.current += 1;
    turnEpoch.current += 1;
    acpSessionRef.current = null;
    acpPrepareRef.current = null;
    activeAcpAgent.current = null;
    acpBaseRef.current = null;
    acpTurnDone.current = true;
    setAcpState("idle");
    setAcpError(null);
    setConfigOptions([]);
    setModeOption(null);
    setModelOption(null);
    setAcpCommands([]);
    setConfigId(null);
    setConfigError(null);
    void (async () => {
      const sessions = await loadSessions();
      const found = sessions.find((item) => item.id === params.id);
      if (!found) {
        router.replace("/");
        return;
      }
      if (!alive.current) return;
      setSession(found);
      setMessages(found.messages);
      if (typeof params.initial === "string" && params.initial.trim()) {
        setDraft(params.initial);
      }
    })();
    return () => {
      alive.current = false;
      cancelRef.current?.();
      const pendingAcp = acpSessionRef.current;
      if (pendingAcp) {
        // 离开页面时让 Agent 停止当前轮次，避免后台继续生成。
        void request("acp_notify", {
          method: "session/cancel",
          params: { sessionId: pendingAcp },
        }, 10000).catch(() => undefined);
      }
      acpSessionRef.current = null;
    };
  }, [params.id, params.initial]);

  const finishAcpTurn = useCallback(async () => {
    if (acpTurnDone.current) return;
    acpTurnDone.current = true;
    const base = acpBaseRef.current;
    acpBaseRef.current = null;
    if (!base) {
      if (alive.current) setStreaming(false);
      return;
    }
    const text = assistantRef.current;
    const next: Message[] = text.trim()
      ? [...base, { role: "assistant", content: text }]
      : base;
    await persist(next);
    if (alive.current) setStreaming(false);
  }, [persist]);

  useEffect(() => {
    if (!session || session.agent?.kind !== "acp") return;
    return onEvent((reply) => {
      if (reply.type !== "acp_update") return;
      const params = (reply.data as {
        params?: { sessionId?: string; update?: Record<string, unknown> };
      })?.params;
      const update = params?.update;
      if (!update) return;
      // 全局广播：只处理当前页面这一轮 ACP 会话的事件。
      if (params?.sessionId && params.sessionId !== acpSessionRef.current) return;
      switch (update.sessionUpdate) {
        case "agent_message_chunk": {
          const content = update.content as { type?: string; text?: string } | undefined;
          const text = content?.type === "text" ? String(content.text ?? "") : "";
          if (!text) return;
          assistantRef.current += text;
          setMessages((current) => {
            const next = [...current];
            const last = next[next.length - 1];
            if (last?.role === "assistant") {
              next[next.length - 1] = { ...last, content: assistantRef.current };
            }
            return next;
          });
          return;
        }
        case "available_commands_update":
          setAcpCommands(parseCommands(update.availableCommands));
          return;
        case "config_option_update":
          setConfigOptions(parseConfigOptions(update.configOptions));
          return;
        case "current_mode_update": {
          const currentModeId = String(update.currentModeId ?? "");
          if (!currentModeId) return;
          setModeOption((current) => (current ? { ...current, current: currentModeId } : current));
          setConfigOptions((current) => current.map((option) => (
            option.category === "mode" ? { ...option, current: currentModeId } : option
          )));
          return;
        }
        case "current_model_update": {
          const currentModelId = String(update.currentModelId ?? "");
          if (!currentModelId) return;
          setModelOption((current) => (current ? { ...current, current: currentModelId } : current));
          setConfigOptions((current) => current.map((option) => (
            option.category === "model" || option.category === "model_config"
              ? { ...option, current: currentModelId }
              : option
          )));
          return;
        }
        case "state_update":
          if (update.state === "running") setStreaming(true);
          if (update.state === "idle") {
            if (acpTurnDone.current) setStreaming(false);
            else void finishAcpTurn();
          }
          return;
        default:
          return;
      }
    });
  }, [session?.agent?.kind, session?.id, finishAcpTurn]);

  const prepareAcp = useCallback(async (agent: AcpSessionAgent): Promise<string | null> => {
    if (acpSessionRef.current) return acpSessionRef.current;
    if (acpPrepareRef.current) return acpPrepareRef.current;
    const gen = generation.current;
    setAcpState("preparing");
    setAcpError(null);
    const task = (async () => {
      try {
        await request("acp_stop").catch(() => undefined);
        await request("acp_select", { id: agent.id });
        await request("acp_start", undefined, 60000);
        activeAcpAgent.current = agent.id;
        let cwd = agent.cwd;
        if (!cwd) {
          const info = (await request("desktop_info")) as { home?: string };
          cwd = info?.home ?? "/";
        }
        const started = await request("acp_request", {
          method: "session/new",
          params: { cwd, mcpServers: [] },
        }, 120000);
        const setup = parseSessionSetup(started);
        if (!setup.sessionId) throw new Error(t("Agent 没有返回会话 ID"));
        if (gen !== generation.current || !alive.current) return null;
        acpSessionRef.current = setup.sessionId;
        setConfigOptions(setup.configOptions);
        setModeOption(setup.modeOption);
        setModelOption(setup.modelOption);
        setAcpCommands(setup.commands);
        setAcpState("ready");
        return setup.sessionId;
      } catch (cause) {
        if (gen === generation.current && alive.current) {
          setAcpState("error");
          setAcpError(cause instanceof Error ? cause.message : String(cause));
        }
        acpSessionRef.current = null;
        throw cause;
      } finally {
        if (gen === generation.current) acpPrepareRef.current = null;
        if (gen !== generation.current) acpSessionRef.current = null;
      }
    })();
    acpPrepareRef.current = task;
    return task;
  }, [t]);

  useEffect(() => {
    if (session?.agent?.kind === "acp") void prepareAcp(session.agent).catch(() => undefined);
  }, [session?.id, session?.agent?.kind, prepareAcp]);

  const finishByok = useCallback(
    async (text: string, base: Message[]) => {
      const next = [...base, { role: "assistant" as const, content: text }];
      await persist(next);
      if (alive.current) setStreaming(false);
    },
    [persist],
  );

  const submit = async (raw: string) => {
    const text = raw.trim();
    if (!text || streaming || !session?.agent) return;
    if (listeningRef.current) {
      ExpoSpeechRecognitionModule.stop();
      setListeningValue(false);
    }
    const nextMessages: Message[] = [...messages, { role: "user", content: text }];
    setDraft("");
    setError(null);
    setSpeechError(null);
    setStreaming(true);
    setMessages(nextMessages);
    await persist(nextMessages);

    if (session.agent.kind === "byok") {
      assistantRef.current = "";
      const cancel = streamChat(
        session.agent.model,
        nextMessages,
        {
          onDelta: (delta) => {
            assistantRef.current += delta;
            setMessages((current) => {
              const next = [...current];
              const last = next[next.length - 1];
              if (last?.role === "assistant") {
                next[next.length - 1] = { ...last, content: assistantRef.current };
              } else {
                next.push({ role: "assistant", content: assistantRef.current });
              }
              return next;
            });
          },
          onDone: () => void finishByok(assistantRef.current, nextMessages),
          onError: (message) => {
            setError(message);
            setStreaming(false);
          },
        },
      );
      cancelRef.current = cancel;
      return;
    }

    try {
      const epoch = turnEpoch.current;
      const sessionId = await prepareAcp(session.agent);
      if (!sessionId) throw new Error(t("Agent 没有返回会话 ID"));
      // 准备会话期间用户按了停止：不要再把这一轮 prompt 发出去。
      if (epoch !== turnEpoch.current) {
        setStreaming(false);
        return;
      }
      assistantRef.current = "";
      acpBaseRef.current = nextMessages;
      acpTurnDone.current = false;
      setMessages((current) => [...current, { role: "assistant", content: "" }]);
      const result = (await request("acp_request", {
        method: "session/prompt",
        params: { sessionId, prompt: [{ type: "text", text }] },
      }, 600000)) as { messageId?: unknown } | undefined;
      if (typeof result?.messageId !== "string") {
        // 流式通知与 prompt 响应走不同通道，留一个事件循环让最后一段文本落地。
        await new Promise((resolve) => setTimeout(resolve, 80));
        await finishAcpTurn();
      }
    } catch (cause) {
      acpSessionRef.current = null;
      acpPrepareRef.current = null;
      setError(cause instanceof Error ? cause.message : String(cause));
      setStreaming(false);
    }
  };

  const stop = async () => {
    turnEpoch.current += 1;
    if (session?.agent?.kind === "acp" && acpSessionRef.current) {
      // ACP 的 session/cancel 是通知（无 id、无响应），不能按请求等回包。
      await request("acp_notify", {
        method: "session/cancel",
        params: { sessionId: acpSessionRef.current },
      }, 10000).catch(() => undefined);
    }
    cancelRef.current?.();
    if (session?.agent?.kind === "acp") {
      await finishAcpTurn();
    }
    setStreaming(false);
  };

  const optionTitle = (option: AcpOption): string => {
    if (option.name) return option.name;
    if (option.source === "mode") return t("模式");
    if (option.source === "model") return t("模型");
    if (isThoughtOption(option)) return t("思考程度");
    return option.id;
  };

  const optionCurrent = (option: AcpOption): string => {
    if (option.kind === "boolean") return option.current ? t("开启") : t("关闭");
    return option.choices.find((choice) => choice.value === option.current)?.name ?? String(option.current);
  };

  const options = useMemo(
    () => (session?.agent?.kind === "acp"
      ? visibleOptions({ configOptions, modeOption, modelOption })
      : []),
    [session?.agent?.kind, configOptions, modeOption, modelOption],
  );
  const activeOption = options.find((option) => `${option.source}:${option.id}` === configId) ?? null;

  const commandQuery = draft.startsWith("/") && !/\s/.test(draft) ? draft.slice(1).toLowerCase() : null;
  const clientCommands: PaletteCommand[] = [
    { name: "new", description: t("新建会话"), source: "client" },
    { name: "settings", description: t("打开设置"), source: "client" },
  ];
  const palette = commandQuery === null
    ? []
    : [...clientCommands, ...(session?.agent?.kind === "acp" ? acpCommands.map((command) => ({
      ...command,
      source: "acp" as const,
    })) : [])]
      .filter((command, index, all) => (
        command.name.toLowerCase().includes(commandQuery)
        && all.findIndex((item) => item.name === command.name) === index
      ));

  const selectCommand = (command: PaletteCommand) => {
    if (command.source === "client") {
      setDraft("");
      if (command.name === "new") {
        router.replace({ pathname: "/", params: { new: "1" } });
      } else {
        router.push("/settings");
      }
      return;
    }
    if (command.inputHint) {
      setDraft(`/${command.name} `);
      return;
    }
    void submit(`/${command.name}`);
  };

  const applyConfig = async (option: AcpOption, value: string | boolean) => {
    if (!acpSessionRef.current) {
      setConfigError(t("ACP 会话尚未就绪"));
      return;
    }
    setConfigBusy(true);
    setConfigError(null);
    try {
      const updated = await setAcpOption(acpSessionRef.current, option, value);
      if (updated) {
        setConfigOptions(updated);
      } else if (option.source === "mode") {
        setModeOption((current) => (current ? { ...current, current: String(value) } : current));
      } else if (option.source === "model") {
        setModelOption((current) => (current ? { ...current, current: String(value) } : current));
      } else {
        setConfigOptions((current) => current.map((item) => (
          item.id === option.id ? { ...item, current: value } : item
        )));
      }
      setConfigId(null);
    } catch (cause) {
      setConfigError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setConfigBusy(false);
    }
  };

  const switchAgent = (agent: SessionAgent) => {
    setAgentPicker(false);
    if (!session) return;
    if (sameAgent(session.agent, agent)) return;
    Alert.alert(t("切换 Agent"), t("切换 Agent 需要新建会话，当前会话会保留。"), [
      { text: t("取消"), style: "cancel" },
      {
        text: t("新建会话"),
        onPress: () => {
          void (async () => {
            const next = await createSessionForAgent(agent);
            router.replace({ pathname: "/chat", params: { id: next.id } });
          })();
        },
      },
    ]);
  };

  if (!session) {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color="#2f6fed" />
      </View>
    );
  }

  const agentLabel = listening
    ? t("正在聆听…")
    : session.agent?.label ?? session.remoteAgent?.label ?? t("未选择 Agent");
  const configChoices = activeOption
    ? activeOption.kind === "boolean"
      ? [
        { value: "true", name: t("开启"), description: undefined },
        { value: "false", name: t("关闭"), description: undefined },
      ]
      : activeOption.choices
    : [];
  const configSelected = (choice: { value: string }) => (
    activeOption?.kind === "boolean"
      ? activeOption.current === (choice.value === "true")
      : activeOption?.current === choice.value
  );

  return (
    <KeyboardAvoidingView
      style={styles.root}
      behavior={Platform.OS === "ios" ? "padding" : undefined}
    >
      <View style={styles.header}>
        <Pressable onPress={() => router.replace("/")} hitSlop={10}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <View style={styles.headerCenter}>
          <Text style={styles.title} numberOfLines={1}>{session.title}</Text>
          <View style={styles.agentRow}>
            <Text style={styles.agent} numberOfLines={1}>
              {streaming
                ? t("正在回复…")
                : session.agent?.label ?? session.remoteAgent?.label ?? t("未选择 Agent")}
            </Text>
            {streaming && <ActivityIndicator size="small" color="#2f6fed" />}
          </View>
        </View>
        <View style={styles.headerSpacer} />
      </View>

      <FlatList
        data={messages}
        keyExtractor={(_, index) => String(index)}
        contentContainerStyle={styles.list}
        renderItem={({ item }) => (
          <View style={[styles.bubble, item.role === "user" ? styles.userBubble : styles.assistantBubble]}>
            <Text style={styles.bubbleText}>{item.content}</Text>
          </View>
        )}
        ListEmptyComponent={
          <Text style={styles.emptyHint}>
            {session.readOnly ? t("没有可显示的消息") : t("发送一条消息开始对话，回复会实时显示。")}
          </Text>
        }
      />

      {error && <Text style={styles.error}>{t(error)}</Text>}
      {acpError && !error && <Text style={styles.error}>{t(acpError)}</Text>}
      {speechError && <Text style={styles.error}>{t(speechError)}</Text>}

      {session.readOnly && (
        <View style={styles.readOnly}>
          <Text style={styles.readOnlyText}>{t("来自桌面端的只读会话，无法在手机上继续。")}</Text>
        </View>
      )}

      {!session.readOnly && (
        <>
          {commandQuery !== null && (
            <View style={styles.palette}>
              <ScrollView keyboardShouldPersistTaps="handled" style={styles.paletteList}>
                {palette.map((command) => (
                  <Pressable key={`${command.source}:${command.name}`} style={styles.commandRow} onPress={() => selectCommand(command)}>
                    <Text style={styles.commandName}>/{command.name}</Text>
                    <View style={styles.commandBody}>
                      <Text style={styles.commandDescription} numberOfLines={1}>{command.description}</Text>
                      {command.inputHint && <Text style={styles.commandHint} numberOfLines={1}>{command.inputHint}</Text>}
                    </View>
                  </Pressable>
                ))}
                {palette.length === 0 && <Text style={styles.paletteEmpty}>{t("没有匹配的命令")}</Text>}
              </ScrollView>
            </View>
          )}

          <View style={styles.composer}>
            <TextInput
              style={styles.input}
              value={draft}
              onChangeText={setDraft}
              placeholder={t("发消息…")}
              placeholderTextColor="#666"
              multiline
            />
            <ScrollView
              horizontal
              showsHorizontalScrollIndicator={false}
              keyboardShouldPersistTaps="handled"
              contentContainerStyle={styles.chipRow}
            >
              <Pressable style={styles.chip} onPress={() => setAgentPicker(true)}>
                <View style={styles.chipDot} />
                <Text style={styles.chipText} numberOfLines={1}>{agentLabel}</Text>
              </Pressable>
              {acpState === "preparing" && (
                <View style={styles.chip}>
                  <ActivityIndicator size="small" color="#2f6fed" />
                  <Text style={styles.chipText}>{t("加载 Agent 配置…")}</Text>
                </View>
              )}
              {options.map((option) => (
                <Pressable
                  key={`${option.source}:${option.id}`}
                  style={styles.chip}
                  onPress={() => {
                    setConfigError(null);
                    setConfigId(`${option.source}:${option.id}`);
                  }}
                >
                  <Text style={styles.chipText} numberOfLines={1}>
                    {optionTitle(option)} · {optionCurrent(option)}
                  </Text>
                </Pressable>
              ))}
            </ScrollView>
            <View style={styles.composerRow}>
              <View style={styles.composerSpacer} />
              {dictationEnabled && speechAvailable && (
                <Pressable
                  style={[styles.mic, listening && styles.micActive, streaming && styles.micDisabled]}
                  onPress={() => void toggleListening()}
                  disabled={streaming}
                  accessibilityLabel={t("语音输入")}
                >
                  <View style={[styles.micCapsule, listening && styles.micInkActive]} />
                  <View style={[styles.micStem, listening && styles.micInkActive]} />
                  <View style={[styles.micBase, listening && styles.micInkActive]} />
                </Pressable>
              )}
              <Pressable
                style={[styles.send, streaming && styles.stop, !streaming && !draft.trim() && styles.sendDisabled]}
                onPress={() => (streaming ? void stop() : void submit(draft))}
                disabled={!streaming && !draft.trim()}
              >
                <Text style={styles.sendText}>{streaming ? t("停止") : t("发送")}</Text>
              </Pressable>
            </View>
          </View>
        </>
      )}

      {!session.readOnly && (
        <SessionAgentPicker
          visible={agentPicker}
          current={session.agent}
          onClose={() => setAgentPicker(false)}
          onSelect={switchAgent}
        />
      )}

      <Modal
        visible={activeOption !== null}
        transparent
        animationType="slide"
        onRequestClose={() => setConfigId(null)}
      >
        <Pressable style={styles.modalBackdrop} onPress={() => setConfigId(null)} />
        <View style={styles.sheet}>
          {activeOption && (
            <>
              <Text style={styles.sheetTitle}>{optionTitle(activeOption)}</Text>
              {activeOption.description && (
                <Text style={styles.sheetDescription}>{activeOption.description}</Text>
              )}
              <ScrollView style={styles.sheetList} keyboardShouldPersistTaps="handled">
                {configChoices.map((choice) => (
                  <Pressable
                    key={choice.value}
                    style={styles.choiceRow}
                    onPress={() => void applyConfig(
                      activeOption,
                      activeOption.kind === "boolean" ? choice.value === "true" : choice.value,
                    )}
                    disabled={configBusy}
                  >
                    <View style={styles.choiceBody}>
                      <Text style={styles.choiceName}>{choice.name}</Text>
                      {choice.description && (
                        <Text style={styles.choiceDescription} numberOfLines={2}>{choice.description}</Text>
                      )}
                    </View>
                    {configSelected(choice) && <View style={styles.selectedDot} />}
                  </Pressable>
                ))}
              </ScrollView>
              {configBusy && <ActivityIndicator color="#2f6fed" style={styles.sheetBusy} />}
              {configError && <Text style={styles.error}>{t(configError)}</Text>}
              <Pressable onPress={() => setConfigId(null)}>
                <Text style={styles.sheetClose}>{t("取消")}</Text>
              </Pressable>
            </>
          )}
        </View>
      </Modal>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414" },
  centered: { flex: 1, backgroundColor: "#141414", alignItems: "center", justifyContent: "center" },
  header: { flexDirection: "row", alignItems: "center", paddingHorizontal: 16, paddingTop: 52, paddingBottom: 12, gap: 12 },
  back: { color: "#2f6fed", fontSize: 15, width: 44 },
  headerCenter: { flex: 1, alignItems: "center" },
  headerSpacer: { width: 44 },
  title: { color: "#fff", fontSize: 15, fontWeight: "600" },
  agentRow: { flexDirection: "row", alignItems: "center", gap: 5, marginTop: 2 },
  agent: { color: "#777", fontSize: 11, maxWidth: "80%" },
  list: { padding: 16, gap: 10 },
  bubble: { maxWidth: "86%", borderRadius: 12, paddingHorizontal: 14, paddingVertical: 10 },
  userBubble: { alignSelf: "flex-end", backgroundColor: "#2f6fed" },
  assistantBubble: { alignSelf: "flex-start", backgroundColor: "#1e1e1e" },
  bubbleText: { color: "#f2f2f2", fontSize: 15, lineHeight: 21 },
  emptyHint: { color: "#666", fontSize: 13, textAlign: "center", marginTop: 40 },
  readOnly: { margin: 12, marginBottom: 28, padding: 14, borderRadius: 12, backgroundColor: "#1a1a1a" },
  readOnlyText: { color: "#888", fontSize: 12, textAlign: "center", lineHeight: 18 },
  error: { color: "#ff6b6b", fontSize: 12, paddingHorizontal: 16, paddingBottom: 6 },
  palette: { marginHorizontal: 12, marginBottom: 6, backgroundColor: "#1e1e1e", borderRadius: 12, overflow: "hidden" },
  paletteList: { maxHeight: 220 },
  commandRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    paddingHorizontal: 14,
    paddingVertical: 10,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  commandName: { color: "#2f6fed", fontSize: 13, fontWeight: "600", width: 96 },
  commandBody: { flex: 1, minWidth: 0 },
  commandDescription: { color: "#ddd", fontSize: 12 },
  commandHint: { color: "#777", fontSize: 11, marginTop: 2 },
  paletteEmpty: { color: "#666", fontSize: 12, padding: 14, textAlign: "center" },
  composer: {
    gap: 8,
    margin: 12,
    marginBottom: 28,
    padding: 12,
    backgroundColor: "#1e1e1e",
    borderRadius: 16,
  },
  input: { minHeight: 40, maxHeight: 140, padding: 0, color: "#fff", fontSize: 15 },
  chipRow: { flexDirection: "row", alignItems: "center", gap: 8, paddingRight: 8 },
  chip: {
    flexDirection: "row",
    alignItems: "center",
    gap: 6,
    borderRadius: 14,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: "#3a3a3a",
    paddingHorizontal: 10,
    paddingVertical: 5,
    maxWidth: 220,
  },
  chipDot: { width: 6, height: 6, borderRadius: 3, backgroundColor: "#2f6fed" },
  chipText: { color: "#aaa", fontSize: 12, flexShrink: 1 },
  composerRow: { flexDirection: "row", alignItems: "center", gap: 10 },
  composerSpacer: { flex: 1 },
  mic: {
    width: 34,
    height: 34,
    borderRadius: 17,
    alignItems: "center",
    justifyContent: "center",
    gap: 1,
    borderWidth: 1,
    borderColor: "#3a3a3a",
  },
  micActive: { backgroundColor: "#2f6fed", borderColor: "#2f6fed" },
  micDisabled: { opacity: 0.4 },
  micCapsule: { width: 6, height: 10, borderRadius: 3, backgroundColor: "#ccc" },
  micStem: { width: 2, height: 4, backgroundColor: "#ccc" },
  micBase: { width: 10, height: 2, borderRadius: 1, backgroundColor: "#ccc" },
  micInkActive: { backgroundColor: "#fff" },
  send: { width: 34, height: 34, borderRadius: 17, backgroundColor: "#2f6fed", alignItems: "center", justifyContent: "center" },
  stop: { backgroundColor: "#333" },
  sendDisabled: { opacity: 0.4 },
  sendText: { color: "#fff", fontSize: 12, fontWeight: "600" },
  modalBackdrop: { flex: 1, backgroundColor: "rgba(0,0,0,0.45)" },
  sheet: {
    backgroundColor: "#1b1b1b",
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    padding: 20,
    paddingBottom: 28,
    maxHeight: "75%",
  },
  sheetTitle: { color: "#fff", fontSize: 17, fontWeight: "700" },
  sheetDescription: { color: "#888", fontSize: 12, lineHeight: 17, marginTop: 6 },
  sheetList: { flexShrink: 1, marginTop: 10, maxHeight: 420 },
  choiceRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 12,
    paddingVertical: 11,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  choiceBody: { flex: 1, minWidth: 0 },
  choiceName: { color: "#fff", fontSize: 14 },
  choiceDescription: { color: "#777", fontSize: 11, marginTop: 2 },
  selectedDot: { width: 10, height: 10, borderRadius: 5, backgroundColor: "#2f6fed" },
  sheetBusy: { marginTop: 10 },
  sheetClose: { color: "#2f6fed", fontSize: 14, textAlign: "center", marginTop: 14 },
});
