import { defineProviderPlugin } from "cursor-byok:plugin";

// This plugin has no provider. The Cursor BYOK host reads its data options
// (`system_prompt`, `override`, `position`, `agents`, `models`) and injects the
// prompt while compiling a run, because the plugin SDK has no middleware hook.
// Ported from magpie's system-prompt middleware:
// https://github.com/magpie-community/plugins/tree/main/packages/system-prompt
export default defineProviderPlugin({ providers: [] });
