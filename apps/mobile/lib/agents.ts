// 桌面端可用的会话 Agent：本机 BYOK 模型与 ACP Agent。
import { request } from "./gateway";

export interface ModelInfo {
  model_hash: string;
  display_name: string;
  type?: string;
}

export interface AcpAgent {
  id: string;
  label: string;
  source: string;
  available: boolean;
}

export interface AgentCatalog {
  models: ModelInfo[];
  agents: AcpAgent[];
}

export async function fetchAgents(): Promise<AgentCatalog> {
  const [modelResult, agentResult] = await Promise.allSettled([request("models"), request("acp_agents")]);
  if (modelResult.status === "rejected" && agentResult.status === "rejected") {
    throw modelResult.reason instanceof Error ? modelResult.reason : new Error(String(modelResult.reason));
  }
  const models = modelResult.status === "fulfilled" && Array.isArray(modelResult.value)
    ? (modelResult.value as ModelInfo[])
    : [];
  const payload = agentResult.status === "fulfilled"
    ? (agentResult.value as { agents?: AcpAgent[] } | undefined)
    : undefined;
  return {
    models,
    agents: Array.isArray(payload?.agents) ? payload.agents : [],
  };
}
