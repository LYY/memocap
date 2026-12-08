import { createTools } from "./tools.js";

export function composeHooks({ runtime, operations, commands, maintenance, policy, learn }) {
  return {
    tool: createTools(operations, maintenance, learn), config: async (config) => { runtime.config(config); maintenance.config(config); await commands.config(config); },
    "chat.params": (input, output) => { maintenance.params(input, output); },
    "tool.execute.before": (input, output) => { maintenance.before(input, output); },
    "tool.execute.after": async (input, output) => {
      if (!["memocap_maintain", "memocap_organize", "memocap_scope", "memocap_recall", "memocap_read", "memocap_remember", "memocap_learn"].includes(input.tool) ||
          typeof output.metadata?.memocap_complete_output !== "string") return;
      output.output = output.metadata.memocap_complete_output;
      output.metadata.truncated = false;
      delete output.metadata.memocap_complete_output;
      delete output.metadata.outputPath;
    },
    "command.execute.before": commands.execute,
    "chat.message": async (hookInput, output) => {
      if (maintenance.owns(hookInput.sessionID)) return;
      maintenance.observe(hookInput, output);
      learn?.observe(hookInput, output);
      await runtime.capture(hookInput, output);
    },
    "experimental.chat.messages.transform": async (hookInput, output) => {
      maintenance.messages(output);
      if (output.messages.some((message) => maintenance.owns(message.info.sessionID))) return;
      await runtime.transform(hookInput, output);
    },
    "experimental.chat.system.transform": (input, output) => { maintenance.system(input, output); },
    "experimental.session.compacting": async (hookInput, output) => {
      await runtime.compact(hookInput);
      output.context.push(policy.rules);
    },
    event: (event) => {
      maintenance.event(event);
      const props = event.event.properties;
      const id = props.sessionID ?? props.info?.sessionID ?? props.part?.sessionID ?? props.info?.id;
      if (!maintenance.owns(id)) {
        learn?.event(event.event);
        return runtime.event(event);
      }
    },
    dispose: async () => { await maintenance.dispose(); await runtime.dispose(); },
  };
}
