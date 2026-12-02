import { defineProviderPlugin } from "cursor-byok:plugin";

// This plugin has no provider. The host reads the installed Cursor version and
// pins it through the version keeper panel.
export default defineProviderPlugin({ providers: [] });
