import { McpServer } from "@modelcontextprotocol/server";

import type { BridgeConfig } from "./config";
import type { HeadlessClient } from "./headless";
import { SERVER_INSTRUCTIONS } from "./instructions";
import type { JobRegistry } from "./jobs";
import type { DurableProductionService } from "./production-requests/service";
import { publishCompactToolSchemas } from "./server/compact-schemas";
import {
  registerContextResources,
  registerWorkflowPrompts,
} from "./server/context";
import { registerCreatorTools } from "./server/creator";
import { registerDraftTools } from "./server/drafts";
import { registerJobTools } from "./server/jobs";
import { registerNarrationRepairTools } from "./server/narration-repair";
import { registerProductionRequestTools } from "./server/production-requests";
import { registerProjectTools } from "./server/projects";
import { registerRenderTools } from "./server/render";
import type { ServerDependencies } from "./server/shared";
import { registerSpeechTools } from "./server/speech";
import { registerTimelineTools } from "./server/timeline";
import { registerTranscriptionTools } from "./server/transcription";
import type { SpeechApplicationService } from "./speech";
import type { TranscriptionApplicationService } from "./transcription";

export const createServer = (
  speech: SpeechApplicationService,
  headless: HeadlessClient,
  jobs: JobRegistry,
  config: BridgeConfig,
  transcription: TranscriptionApplicationService,
  production?: DurableProductionService
) => {
  const server = publishCompactToolSchemas(
    new McpServer(
      { name: "opencut-agent-bridge", version: "0.1.0" },
      { instructions: SERVER_INSTRUCTIONS }
    )
  );
  const dependencies: ServerDependencies = {
    config,
    headless,
    jobs,
    production,
    session: { activeProjectId: null },
    speech,
    transcription,
  };

  registerBridgeCapabilities(server, dependencies);
  return server;
};

// Registers every tool, resource and prompt. createServer publishes the tool
// schemas compacted; tests register onto a plain server to compare.
export const registerBridgeCapabilities = (
  server: McpServer,
  dependencies: ServerDependencies
) => {
  registerProjectTools(server, dependencies);
  registerTimelineTools(server, dependencies);
  registerRenderTools(server, dependencies);
  registerProductionRequestTools(server, dependencies);
  registerSpeechTools(server, dependencies);
  registerJobTools(server, dependencies);
  registerDraftTools(server, dependencies);
  registerTranscriptionTools(server, dependencies);
  registerCreatorTools(server, dependencies);
  registerNarrationRepairTools(server, dependencies);
  registerContextResources(server, dependencies);
  registerWorkflowPrompts(server);
};
