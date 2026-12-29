export type ActiveTab =
  | "chat"
  | "rag"
  | "solutions"
  | "vision"
  | "prompts"
  | "models"
  | "settings";

export type LocalRuntime = "ollama" | "llama_cpp" | "apple_mlx";

export interface LiveToolEvent {
  kind: "tool_call" | "tool_result" | "hitl_pending";
  toolName: string;
  approvalId?: string;
  status?: string;
  reason?: string;
  payload: unknown;
}

export interface UpdateProgress {
  downloaded: number;
  total?: number | null;
  stage?: string;
}
