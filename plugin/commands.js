import { exactPlacement } from "./discovery.js";
import { commandUsage, memoryHelp, organizationCommand } from "./memory-help.js";
import { InvalidScopePaths } from "./operations.js";
import { failure, textPart } from "./protocol.js";

function quotedArguments(raw) {
  const args = [];
  let token;
  let quote;
  for (const character of raw) {
    if (quote) {
      if (character === quote) quote = undefined;
      else token += character;
    } else if (character === '"' || character === "'") {
      quote = character;
      token ??= "";
    } else if (/\s/.test(character)) {
      if (token !== undefined) args.push(token);
      token = undefined;
    } else token = (token ?? "") + character;
  }
  if (quote) return undefined;
  if (token !== undefined) args.push(token);
  return args;
}

function listArguments(args) {
  if (!args || args.length > 2) return false;
  const [placement, offset = "0"] = args;
  const domain = /^domain:(?!(?:global|universal|repository)$)[a-z0-9][a-z0-9._-]*(?:\/[a-z0-9][a-z0-9._-]*)*$/;
  return exactPlacement(placement) && (!placement.startsWith("domain:") || domain.test(placement)) &&
    /^\d+$/.test(offset);
}

export function createCommands(operations, runtime, policy, learn) {
  let registered = false;
  const definition = { description: "Memory help, learn, organize, status, scopes, list, recent, why; scope, recall, or request remember.",
    template: "memocap /memory request; command hook supplies the actual structured receipt." };

  async function dispatch(command, raw, context) {
    if (command === "help") return memoryHelp("help", raw.trim().length > 0);
    if (command === "learn") return learn?.start(context.sessionID, raw.trim()) ?? { status: "blocked", error: { code: "learn_unavailable" } };
    if (command === "organize") {
      const parsed = organizationCommand(raw);
      return parsed.help ?? operations.organization.preview(parsed.selection, context);
    }
    if (command === "remember") {
      if (!raw.trim() || raw.includes("\0")) return commandUsage(command);
      return { status: "not_run", tool: "memocap_remember", arguments: { content: raw }, reason: "permission_aware_tool_required" };
    }
    if (command === "recall") return raw.trim() ? operations.recall({ query: raw }, context) : operations.refreshRecall(context);
    const args = quotedArguments(raw);
    if (command === "scope") {
      if (!args?.length) return commandUsage(command);
      try { return await operations.scope({ paths: args }, context); }
      catch (error) {
        if (error instanceof InvalidScopePaths) return commandUsage(command);
        throw error;
      }
    }
    if (command === "list") {
      if (!listArguments(args)) return commandUsage(command);
    } else if (!args) throw Object.assign(new Error("Unclosed argument quote"), { code: "invalid_request" });
    const payload = await operations.inspect(command || "status", args, context);
    return (!command || command === "status") && policy ? { ...payload, policy } : payload;
  }

  return {
    async config(config) {
      config.command ??= {};
      if (config.command.memory && config.command.memory !== definition) {
        runtime.warnings.push({ code: "command_conflict", command: "memory" });
        await runtime.report("command_conflict");
        return;
      }
      config.command.memory = definition;
      registered = true;
    },
    async execute(input, output) {
      if (input.command !== "memory" || !registered) return;
      const parsed = /^\s*(\S+)?(?:\s([\s\S]*))?$/.exec(input.arguments);
      let payload;
      try {
        if (!parsed) throw Object.assign(new Error("Invalid command"), { code: "invalid_request" });
        payload = await dispatch(parsed[1] ?? "status", parsed[2] ?? "", { sessionID: input.sessionID,
          messageID: output.parts.find((part) => part.messageID)?.messageID });
      } catch (error) { payload = failure(error); }
      const state = runtime.stateFor(input.sessionID);
      const quiet = ["organize", "help", "learn"].includes(parsed?.[1]);
      if (quiet) runtime.invalidate(state);
      state.messageID = output.parts.find((part) => part.messageID)?.messageID ?? state.messageID;
      output.parts.splice(0, output.parts.length,
        textPart(state, JSON.stringify(payload), { owner: "memocap_command", status: payload.status,
          ...(quiet ? { command: parsed[1], suppress_auto_recall: true } : {}) }));
    },
  };
}
