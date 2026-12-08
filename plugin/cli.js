import { captureExecutionProfile } from './capture/execution-profile.js';
import { createCommands } from "./commands.js";
import { composeHooks } from "./hooks.js";
import { createLearn } from "./learn.js";
import { createMaintenance } from "./maintenance/runtime.js";
import { createOperations } from "./operations.js";
import { createOrganization } from "./organization.js";
import { loadPolicy } from "./policy.js";
import { createRecallRuntime } from "./recall.js";

export async function memocap(input, options = {}) {
  const profile = captureExecutionProfile(
    options.captureExecutionMs === undefined ? 60000 : options.captureExecutionMs,
    options.maintenanceExecutionMs === undefined ? 60000 : options.maintenanceExecutionMs,
  );
  const policy = loadPolicy(options);
  const runtime = createRecallRuntime(input, options);
  const operations = { ...createOperations(runtime), organization: createOrganization(runtime, policy) };
  const learn = createLearn(input, operations);
  const commands = createCommands(operations, runtime, policy.provenance, learn);
  const maintenance = createMaintenance({ ...input, captureExecutionMs: profile.capture_ms, maintenanceExecutionMs: profile.maintenance_ms, maintenanceObservation: options.maintenanceObservation }, runtime);
  return composeHooks({ runtime, operations, commands, maintenance, policy, learn });
}
