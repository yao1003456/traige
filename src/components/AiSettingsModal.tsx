import React, { useEffect, useState } from "react";
import {
  Check,
  Cpu,
  Eye,
  EyeOff,
  KeyRound,
  Sliders,
  Trash2,
  X,
} from "lucide-react";
import type {
  AiSettingsView,
  AiUsageSummary,
  UpdateAiSettingsInput,
} from "../types/triage";
import { formatEstimatedUsd } from "../state/useTriageStore";

export interface AiSettingsModalProps {
  open: boolean;
  settings: AiSettingsView | null;
  usage?: AiUsageSummary | null;
  busy: boolean;
  onClose: () => void;
  onSave: (input: UpdateAiSettingsInput) => Promise<AiSettingsView | null>;
  onResetUsage?: () => Promise<AiUsageSummary | null>;
}

const GEMINI_PRESET_MODELS = [
  {
    value: "gemini-3.5-flash-lite",
    label: "gemini-3.5-flash-lite — Fast (Default)",
  },
  {
    value: "gemini-3.1-flash-lite",
    label: "gemini-3.1-flash-lite — Lowest cost",
  },
  {
    value: "gemini-3.8-flash",
    label: "gemini-3.8-flash — Higher accuracy",
  },
  {
    value: "gemini-3.1-pro-preview",
    label: "gemini-3.1-pro-preview — Deep critique",
  },
  { value: "gemini-2.5-pro", label: "gemini-2.5-pro — Legacy Pro" },
];

const OLLAMA_PRESET_MODELS = [
  { value: "qwen3-vl:4b", label: "qwen3-vl:4b — Best for 8 GB VRAM" },
  { value: "gemma3:4b", label: "gemma3:4b — Lightweight (8 GB VRAM)" },
  { value: "llama3.2-vision", label: "llama3.2-vision — 11B (Default)" },
  { value: "qwen2.5vl", label: "qwen2.5vl — Vision-Language" },
  { value: "llava", label: "llava — Standard" },
];

export const AiSettingsModal: React.FC<AiSettingsModalProps> = ({
  open,
  settings,
  usage,
  busy,
  onClose,
  onSave,
  onResetUsage,
}) => {
  const [provider, setProvider] = useState<"gemini" | "ollama">(
    settings?.provider === "ollama" ? "ollama" : "gemini",
  );
  const [model, setModel] = useState("gemini-3.5-flash-lite");
  const [customModel, setCustomModel] = useState("");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [clearStoredKey, setClearStoredKey] = useState(false);
  const [ollamaEndpoint, setOllamaEndpoint] = useState(
    settings?.ollamaEndpoint ?? "http://127.0.0.1:11434",
  );
  const [ollamaModel, setOllamaModel] = useState("llama3.2-vision");
  const [customOllamaModel, setCustomOllamaModel] = useState("");
  const [maxImageEdge, setMaxImageEdge] = useState(
    settings?.maxImageEdge ?? 896,
  );
  const [autoApply, setAutoApply] = useState(
    settings?.autoApplySuggestions ?? false,
  );

  useEffect(() => {
    if (!open) {
      return;
    }
    const activeProvider =
      settings?.provider === "ollama" ? "ollama" : "gemini";
    setProvider(activeProvider);

    const currentGeminiModel =
      activeProvider === "gemini"
        ? (settings?.model ?? "gemini-3.5-flash-lite")
        : "gemini-3.5-flash-lite";
    const isGeminiPreset = GEMINI_PRESET_MODELS.some(
      (m) => m.value === currentGeminiModel,
    );
    setModel(isGeminiPreset ? currentGeminiModel : "custom");
    setCustomModel(isGeminiPreset ? "" : currentGeminiModel);

    const currentOllamaModel =
      settings?.ollamaModel ??
      (activeProvider === "ollama" ? settings?.model : undefined) ??
      "llama3.2-vision";
    const isOllamaPreset = OLLAMA_PRESET_MODELS.some(
      (m) => m.value === currentOllamaModel,
    );
    setOllamaModel(isOllamaPreset ? currentOllamaModel : "custom");
    setCustomOllamaModel(isOllamaPreset ? "" : currentOllamaModel);
    setOllamaEndpoint(settings?.ollamaEndpoint ?? "http://127.0.0.1:11434");

    setApiKeyInput("");
    setShowKey(false);
    setClearStoredKey(false);
    setMaxImageEdge(settings?.maxImageEdge ?? 896);
    setAutoApply(settings?.autoApplySuggestions ?? false);
  }, [open, settings]);

  if (!open) {
    return null;
  }

  const resolvedGeminiModel =
    model === "custom"
      ? customModel.trim() || "gemini-3.5-flash-lite"
      : model;
  const resolvedOllamaModel =
    ollamaModel === "custom"
      ? customOllamaModel.trim() || "llama3.2-vision"
      : ollamaModel;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const payload: UpdateAiSettingsInput =
      provider === "ollama"
        ? {
            provider: "ollama",
            model: resolvedOllamaModel,
            ollamaEndpoint:
              ollamaEndpoint.trim() || "http://127.0.0.1:11434",
            ollamaModel: resolvedOllamaModel,
            maxImageEdge,
            autoApplySuggestions: autoApply,
          }
        : {
            provider: "gemini",
            model: resolvedGeminiModel,
            maxImageEdge,
            autoApplySuggestions: autoApply,
          };

    if (provider === "gemini") {
      if (clearStoredKey) {
        payload.apiKey = "";
      } else if (apiKeyInput.trim().length > 0) {
        payload.apiKey = apiKeyInput.trim();
      }
    }

    const saved = await onSave(payload);
    if (saved) {
      onClose();
    }
  };

  return (
    <div
      className="modal-backdrop"
      data-testid="ai-settings-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="ai-settings-title"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="modal-card">
        <div className="modal-header">
          <div className="modal-title-group">
            <Sliders size={15} className="ai-accent-icon" />
            <h2 id="ai-settings-title">Provider &amp; Review Settings</h2>
          </div>
          <button
            type="button"
            className="btn btn-secondary btn-compact"
            onClick={onClose}
            aria-label="Close AI settings"
          >
            <X size={14} />
          </button>
        </div>

        <form className="modal-body" onSubmit={(e) => void handleSubmit(e)}>
          <div className="form-field">
            <label htmlFor="ai-provider-select">AI Provider</label>
            <select
              id="ai-provider-select"
              className="select-input"
              value={provider}
              onChange={(e) =>
                setProvider(e.target.value === "ollama" ? "ollama" : "gemini")
              }
              data-testid="ai-provider-select"
            >
              <option value="gemini">Gemini (Cloud Vision API)</option>
              <option value="ollama">Ollama (Local Vision Server)</option>
            </select>
          </div>

          {provider === "gemini" ? (
            <>
              <div className="form-field">
                <label htmlFor="gemini-api-key">
                  <KeyRound size={13} /> Gemini API Key
                </label>
                <div className="key-status-row" data-testid="ai-key-status">
                  {settings?.apiKeyConfigured ? (
                    <span className="badge-ok">
                      Configured ({settings.apiKeyPreview ?? "stored"}
                      {settings.apiKeySource === "env"
                        ? " · from GEMINI_API_KEY"
                        : ""}
                      )
                    </span>
                  ) : (
                    <span className="badge-warn">No API key configured</span>
                  )}
                  {settings?.apiKeyConfigured &&
                    settings.apiKeySource === "settings" && (
                      <button
                        type="button"
                        className={`btn btn-sm ${clearStoredKey ? "btn-reject-active" : "btn-secondary"}`}
                        onClick={() => {
                          setClearStoredKey((prev) => !prev);
                          setApiKeyInput("");
                        }}
                      >
                        <Trash2 size={12} />
                        <span>{clearStoredKey ? "Will Clear" : "Clear Key"}</span>
                      </button>
                    )}
                </div>
                <div className="key-input-wrap">
                  <input
                    id="gemini-api-key"
                    type={showKey ? "text" : "password"}
                    className="text-input key-input"
                    placeholder={
                      settings?.apiKeyConfigured
                        ? "Enter a new key to replace current key..."
                        : "AIzaSy..."
                    }
                    value={apiKeyInput}
                    disabled={clearStoredKey}
                    onChange={(e) => setApiKeyInput(e.target.value)}
                    autoComplete="off"
                  />
                  <button
                    type="button"
                    className="btn btn-secondary btn-compact"
                    aria-label={showKey ? "Hide API key" : "Show API key"}
                    onClick={() => setShowKey((prev) => !prev)}
                  >
                    {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                  </button>
                </div>
                <p className="field-hint">
                  Stored locally in your Triage catalog database and sent only via
                  the <code>x-goog-api-key</code> HTTPS header to Gemini.
                </p>
              </div>

              <div className="form-field">
                <label htmlFor="gemini-model-select">Gemini Model</label>
                <select
                  id="gemini-model-select"
                  className="select-input"
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                >
                  {GEMINI_PRESET_MODELS.map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                  <option value="custom">Custom model ID...</option>
                </select>
                {model === "custom" && (
                  <input
                    type="text"
                    className="text-input"
                    placeholder="e.g. gemini-2.5-flash-preview"
                    aria-label="Custom Gemini model ID"
                    value={customModel}
                    onChange={(e) => setCustomModel(e.target.value)}
                  />
                )}
              </div>
            </>
          ) : (
            <>
              <div className="form-field">
                <label htmlFor="ollama-endpoint-input">
                  <Cpu size={13} /> Ollama Endpoint URL
                </label>
                <input
                  id="ollama-endpoint-input"
                  type="text"
                  className="text-input"
                  placeholder="http://127.0.0.1:11434"
                  value={ollamaEndpoint}
                  onChange={(e) => setOllamaEndpoint(e.target.value)}
                  data-testid="ollama-endpoint-input"
                />
                <p className="field-hint">
                  Connects directly to your local Ollama server (
                  <code>/api/chat</code>). No API key required.
                </p>
              </div>

              <div className="form-field">
                <label htmlFor="ollama-model-select">Ollama Vision Model</label>
                <select
                  id="ollama-model-select"
                  className="select-input"
                  value={ollamaModel}
                  onChange={(e) => setOllamaModel(e.target.value)}
                  data-testid="ollama-model-select"
                >
                  {OLLAMA_PRESET_MODELS.map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                  <option value="custom">Custom model ID...</option>
                </select>
                {ollamaModel === "custom" && (
                  <input
                    type="text"
                    className="text-input"
                    placeholder="e.g. llama3.2-vision:11b"
                    aria-label="Custom Ollama model ID"
                    value={customOllamaModel}
                    onChange={(e) => setCustomOllamaModel(e.target.value)}
                  />
                )}
              </div>
            </>
          )}

          <div className="form-field">
            <label htmlFor="ai-max-edge-select">Preview Resize Limit</label>
            <select
              id="ai-max-edge-select"
              className="select-input"
              value={maxImageEdge}
              onChange={(e) => setMaxImageEdge(Number(e.target.value))}
            >
              <option value={768}>768 px — Fastest</option>
              <option value={896}>896 px — Balanced (Default)</option>
              <option value={1024}>1024 px — High detail</option>
            </select>
            <p className="field-hint">
              Full-resolution sharpness and clipping metrics are sent alongside
              each resized preview.
            </p>
          </div>

          <label className="checkbox-field">
            <input
              type="checkbox"
              checked={autoApply}
              onChange={(e) => setAutoApply(e.target.checked)}
            />
            <span>
              Apply suggested picks and ratings to unflagged photos automatically
            </span>
          </label>

          {usage && (
            <div className="ai-usage-card" data-testid="ai-usage-section">
              <div className="ai-usage-header">
                <span>API Usage &amp; Estimated Spend</span>
                {onResetUsage && (
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    disabled={busy || usage.totalRequests === 0}
                    onClick={() => void onResetUsage()}
                    data-testid="reset-ai-usage-btn"
                  >
                    Reset
                  </button>
                )}
              </div>
              <dl className="ai-usage-grid">
                <div>
                  <dt>API Calls</dt>
                  <dd>{usage.totalRequests.toLocaleString()}</dd>
                </div>
                <div>
                  <dt>Photos Reviewed</dt>
                  <dd>
                    {usage.totalPhotosEvaluated.toLocaleString()}
                    {usage.totalMoodProposals > 0
                      ? ` (+${usage.totalMoodProposals} moods)`
                      : ""}
                  </dd>
                </div>
                <div>
                  <dt>Input / Output Tokens</dt>
                  <dd>
                    {usage.inputTokens.toLocaleString()} /{" "}
                    {usage.outputTokens.toLocaleString()}
                  </dd>
                </div>
                <div>
                  <dt>Estimated Spend</dt>
                  <dd data-testid="ai-usage-cost">
                    {formatEstimatedUsd(usage.estimatedCostUsd)}
                  </dd>
                </div>
              </dl>
              <p className="field-hint">
                Tracked locally from provider responses using standard paid-tier
                rates (Free Tier is $0). Check actual billing &amp; quota in
                Google AI Studio.
              </p>
            </div>
          )}

          <div className="modal-footer">
            <button
              type="button"
              className="btn btn-secondary"
              onClick={onClose}
              disabled={busy}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="btn btn-ai"
              disabled={busy}
              data-testid="save-ai-settings-btn"
            >
              <Check size={14} />
              <span>Save Settings</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
