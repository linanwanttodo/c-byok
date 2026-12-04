// ACP 会话选项：兼容 v1 modes 与 v2 configOptions / availableCommands。
import { request } from "./gateway";

export interface AcpChoice {
  value: string;
  name: string;
  description?: string;
}

export type AcpOptionSource = "config" | "mode" | "model";

export interface AcpOption {
  id: string;
  name: string;
  description?: string;
  category: string | null;
  kind: "select" | "boolean";
  current: string | boolean;
  choices: AcpChoice[];
  source: AcpOptionSource;
}

export interface AcpCommand {
  name: string;
  description: string;
  inputHint?: string;
}

export interface AcpSessionSetup {
  sessionId: string;
  configOptions: AcpOption[];
  modeOption: AcpOption | null;
  modelOption: AcpOption | null;
  commands: AcpCommand[];
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : null;
}

function text(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

function array(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function parseChoices(value: unknown): AcpChoice[] {
  const choices: AcpChoice[] = [];
  for (const raw of array(value)) {
    const item = record(raw);
    if (!item) continue;
    if (Array.isArray(item.options)) {
      for (const nested of parseChoices(item.options)) {
        if (!choices.some((choice) => choice.value === nested.value)) choices.push(nested);
      }
      continue;
    }
    const choiceValue = text(item.value) ?? text(item.id);
    if (!choiceValue) continue;
    const choiceName = text(item.name) ?? choiceValue;
    choices.push({
      value: choiceValue,
      name: choiceName,
      description: text(item.description) ?? undefined,
    });
  }
  return choices;
}

function parseConfigOption(raw: unknown): AcpOption | null {
  const item = record(raw);
  if (!item) return null;
  const id = text(item.configId) ?? text(item.id);
  if (!id) return null;
  const type = text(item.type);
  const name = text(item.name) ?? "";
  const description = text(item.description) ?? undefined;
  const category = text(item.category);
  if (type === "boolean") {
    return {
      id,
      name,
      description,
      category,
      kind: "boolean",
      current: item.currentValue === true,
      choices: [],
      source: "config",
    };
  }
  if (type === "select" || Array.isArray(item.options)) {
    const choices = parseChoices(item.options);
    if (choices.length === 0) return null;
    const current = text(item.currentValue) ?? choices[0].value;
    return {
      id,
      name,
      description,
      category,
      kind: "select",
      current,
      choices,
      source: "config",
    };
  }
  return null;
}

export function parseConfigOptions(value: unknown): AcpOption[] {
  return array(value)
    .map(parseConfigOption)
    .filter((option): option is AcpOption => option !== null);
}

function parseModes(raw: unknown): AcpOption | null {
  const item = record(raw);
  if (!item || !Array.isArray(item.availableModes)) return null;
  const choices: AcpChoice[] = [];
  for (const mode of array(item.availableModes)) {
    const value = record(mode);
    if (!value) continue;
    const id = text(value.id);
    if (!id) continue;
    choices.push({
      value: id,
      name: text(value.name) ?? id,
      description: text(value.description) ?? undefined,
    });
  }
  if (choices.length === 0) return null;
  return {
    id: "mode",
    name: "",
    category: "mode",
    kind: "select",
    current: text(item.currentModeId) ?? choices[0].value,
    choices,
    source: "mode",
  };
}

function parseModels(raw: unknown): AcpOption | null {
  const item = record(raw);
  if (!item || !Array.isArray(item.availableModels)) return null;
  const choices: AcpChoice[] = [];
  for (const model of array(item.availableModels)) {
    const value = record(model);
    if (!value) continue;
    const id = text(value.modelId) ?? text(value.id);
    if (!id) continue;
    choices.push({
      value: id,
      name: text(value.name) ?? id,
      description: text(value.description) ?? undefined,
    });
  }
  if (choices.length === 0) return null;
  return {
    id: "model",
    name: "",
    category: "model",
    kind: "select",
    current: text(item.currentModelId) ?? choices[0].value,
    choices,
    source: "model",
  };
}

export function parseCommands(value: unknown): AcpCommand[] {
  const commands: AcpCommand[] = [];
  for (const raw of array(value)) {
    const item = record(raw);
    if (!item) continue;
    const type = text(item.type);
    if (type && type !== "command") continue;
    const name = text(item.name)?.replace(/^\//, "");
    if (!name) continue;
    const input = record(item.input);
    commands.push({
      name,
      description: text(item.description) ?? "",
      inputHint: input ? text(input.hint) ?? undefined : undefined,
    });
  }
  return commands;
}

export function parseSessionSetup(value: unknown): AcpSessionSetup {
  const item = record(value) ?? {};
  return {
    sessionId: text(item.sessionId) ?? "",
    configOptions: parseConfigOptions(item.configOptions),
    modeOption: parseModes(item.modes),
    modelOption: parseModels(item.models),
    commands: parseCommands(item.availableCommands),
  };
}

export function visibleOptions(setup: {
  configOptions: AcpOption[];
  modeOption: AcpOption | null;
  modelOption: AcpOption | null;
}): AcpOption[] {
  const options = [...setup.configOptions];
  const hasMode = options.some((option) => option.category === "mode");
  const hasModel = options.some((option) => option.category === "model" || option.category === "model_config");
  if (setup.modeOption && !hasMode) options.push(setup.modeOption);
  if (setup.modelOption && !hasModel) options.push(setup.modelOption);
  const priority = (option: AcpOption) => {
    if (option.category === "model" || option.category === "model_config") return 0;
    if (isThoughtOption(option)) return 1;
    if (option.category === "mode") return 2;
    return 3;
  };
  return options.sort((left, right) => priority(left) - priority(right));
}

export function isThoughtOption(option: AcpOption): boolean {
  return option.category !== null && /thought|reasoning/i.test(option.category);
}

export async function setAcpOption(
  sessionId: string,
  option: AcpOption,
  value: string | boolean,
): Promise<AcpOption[] | null> {
  if (option.source === "mode") {
    await request("acp_request", {
      method: "session/set_mode",
      params: { sessionId, modeId: String(value) },
    }, 30000);
    return null;
  }
  if (option.source === "model") {
    await request("acp_request", {
      method: "session/set_model",
      params: { sessionId, modelId: String(value) },
    }, 30000);
    return null;
  }
  const result = await request("acp_request", {
    method: "session/set_config_option",
    params: {
      sessionId,
      configId: option.id,
      type: option.kind === "boolean" ? "boolean" : "id",
      value,
    },
  }, 30000);
  const data = record(result);
  if (!data || !Array.isArray(data.configOptions)) return null;
  return parseConfigOptions(data.configOptions);
}
