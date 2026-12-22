# Business Review MCP

A local stdio server for source-grounded reviews. Requires Git, Python 3.10+ and
an API endpoint supporting OpenAI Chat Completions or Anthropic Messages with
tool calls. No Codex account is needed for this wheel.

Set BRM_CONFIG to the absolute path of a trusted TOML file, then run
`uvx business-review-mcp mcp`. Example configuration:

```toml
[workspace]
root = "/absolute/parent/of/git/repositories"
state_dir = "/absolute/private/review-data"
[model]
provider = "openai-compatible"
base_url = "https://api.openai.com/v1"
model = "replace-with-your-model"
api_key_env = "BRM_API_KEY"
```

For Anthropic use provider `anthropic` and a base URL ending in `/v1`.
Set the named environment variable in the MCP client. Use `business-review-mcp
export-skills <new-directory>` to export optional instructions. The server
does not need them installed separately.

Only connect trusted clients. The configured model receives task materials
and selected source lines. All stages share one model and use separate message
histories. These are application-level boundaries, not OS sandboxes.
Only authorize trusted repositories and fixed commits without sensitive data.
Keep the state directory private. It contains prompts, reports and logs.
