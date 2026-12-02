# System Prompt

New API's 系统提示词 (a channel's `system_prompt` and its override switch) for
the Cursor BYOK host. Ported from magpie's middleware:

<https://github.com/magpie-community/plugins/tree/main/packages/system-prompt>

## Host-injected

The plugin SDK has no middleware hooks, and this plugin deliberately defines no
providers. The host reads the plugin's `options` data and injects the prompt
while compiling a Cursor run:

- no existing system prompt: the agent gets ours;
- existing prompt: it stays unchanged unless `override` is true; then ours is
  placed by `position`, `"append"` (default, after the agent's own prompt so its
  cache prefix stays intact) or `"prepend"`;
- `agents`: applies only to the listed agent ids (the host uses the request
  harness or `cursor`);
- `models`: applies only to model names that begin with one of these prefixes,
  case aside, at the start of the whole id or after any `/` segment.

Options are edited in the plugin management page or via
`GET/PUT /__byok-api__/api/plugins/system-prompt/options`.
