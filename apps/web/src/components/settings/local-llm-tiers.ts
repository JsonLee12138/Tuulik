import type { LocalLlmRuntimeStatus, LocalLlmTier } from "@/services/transport";

export const LOCAL_LLM_ENDPOINT = "http://127.0.0.1:18422/v1";

export const LOCAL_LLM_TIER_SPECS: ReadonlyArray<{
  tier: LocalLlmTier;
  modelId: string;
  recommended?: boolean;
}> = [
  { tier: "lite", modelId: "qwen3.5-0.8b-q8_0" },
  { tier: "balanced", modelId: "qwen3.5-2b-q4_k_m", recommended: true },
  { tier: "pro", modelId: "qwen3.5-4b-q4_k_m" },
];

export function localLlmTierFromModelId(modelId: string): LocalLlmTier | null {
  const normalized = modelId.trim().toLowerCase();
  const hit = LOCAL_LLM_TIER_SPECS.find((spec) => spec.modelId === normalized);

  return hit ? hit.tier : null;
}

export function isLocalLlmModelInstalled(
  status: LocalLlmRuntimeStatus | undefined,
  modelId: string,
): boolean {
  if (!status?.installed || status.installedTiers.length === 0) {
    return false;
  }

  const tier = localLlmTierFromModelId(modelId);

  return tier !== null && status.installedTiers.includes(tier);
}
