# Provider coverage ledger

27 December 2026 • Inventory only. **Every entry is untested by AntiGem Agent.** Use the [provider design](../docs/03-providers.md) to move from catalog metadata to a verified model route. This file is a planning baseline and carries no credentials, executable packages, runtime allowlist or remote configuration.

## Two different snapshots

| Source | IDs | Provider-specific model records | SHA-256 of response bytes |
| --- | ---: | ---: | --- |
| [Models.dev default v1](https://models.dev/api.json) | 330 | 10,871 | `5d31be514fc4864ddee953faf2dee5845f34e0819623b6a43d1dd58db0906f9c` |
| [OpenCode query against its configured default host](https://models.opencode.ai/experimental/v2.0/api.json?type=chat,decision,image,video,realtime,embedding,transcription,speech&include=openai-codex,openai-chatgpt) | 336 | 12,119 | `439d30f1d642cb4c89f348be5477a32c8fb1c77c2353aec26012aeba47c51deb` |

The [source query](https://github.com/anomalyco/opencode/blob/e14884beeebbecff74194ec7bd68c637e8d2bcb7/packages/core/src/models-dev.ts#L931-L935) is a moving endpoint. The hashes identify our inputs, not a guarantee that the same URL will return those bytes later. [Models.dev format](https://github.com/anomalyco/models.dev/blob/df6a5cb22de182bb2b4d420d2088ff751c9da158/README.md) • [License notice](models-dev-LICENSE.txt).

- The 338 distinct strings below are the union of two feeds. Two v1-only IDs should be investigated as possible migration aliases. The v2 query includes `openai-codex` and `openai-chatgpt` as opt-in model lists. [OpenCode groups those under OpenAI](https://github.com/anomalyco/opencode/blob/e14884beeebbecff74194ec7bd68c637e8d2bcb7/packages/core/src/models-dev.ts#L201-L207). Counts are neither unique companies nor a promise of selectable, licensed integrations.
- v1 lists 289 providers with the OpenAI-compatible SDK label. v2 assigns APIs per model. Of its 336 IDs, 330 include a chat record, 327 include a chat record declaring tool support, and 52 have image model records. Capabilities still require route-specific evidence.
- v2 has 10,508 chat, 430 image, 296 embedding, 286 video, 194 speech, 180 decision, 174 transcription and 51 realtime records. A single underlying model can appear under many providers.
- The four foundation families touch 10,328 of 10,508 chat records in metadata. This arithmetic tests for at least one listed API name only. It says nothing about credentials, response compatibility, actual tool quality or access.
- Account discovery, user deployments, local servers, plugin-only providers and custom endpoints can be absent. Track those separately in the [OpenCode parity queue](../docs/03-providers.md#beyond-the-catalog). Never hide a manual model because the catalog missed it.

## What the first four codecs would miss

The remaining 180 records labeled chat have none of the four foundation API names. The first four rows below justify additional work on specific adapters. For OCR and moderation, investigate the actual task before offering the record as a chat option. The inventory includes these specialized entries because the source labels them chat.

| Only advertised route | Records | Provider IDs | Follow-up |
| --- | ---: | --- | --- |
| converse | 162 | amazon-bedrock | Prioritize Bedrock after the four foundation codecs. Include regional auth and tool-result projection. |
| invoke-model | 2 | amazon-bedrock | Identify the model-specific payload contract. |
| interactions | 2 | google | Add a distinct interaction-state adapter. |
| workers-ai-run | 1 | cloudflare-workers-ai | Review account routing, tenant scope and response shape. |
| ocr | 11 | munito, munito-eu, google-vertex, zhipuai, zai, mistral | Treat as an extraction operation unless proven otherwise. |
| moderations | 2 | openai, mistral | Treat as a classifier unless proven otherwise. |

Some other routes, such as Cohere Chat, appear alongside a foundation route. A provider may require the specialized dialect for full feature fidelity. Test those cases even when the fallback can answer a plain question.

## API backlog

Count each v2 model once per offered API for 15,465 route entries across 29 names. Counts overlap. Classify by the actual operation too. Some nominal chat records expose specialized tasks. Resolve non-chat APIs only for suitable operations. Validate authentication per route, including alternate endpoints on one brand.

| API key in v2 | IDs | Records | Chat records | Image records | Workstream |
| --- | --- | --- | --- | --- | --- |
| `chat-completions` | 320 | 9715 | 9574 | 90 | Foundation |
| `responses` | 82 | 2153 | 2152 | 0 | Foundation |
| `messages` | 87 | 1698 | 1697 | 0 | Foundation |
| `embeddings` | 47 | 274 | 0 | 0 | Utility |
| `images` | 39 | 271 | 0 | 271 | Images |
| `videos` | 29 | 221 | 0 | 0 | Media and live |
| `converse` | 1 | 192 | 192 | 0 | Specialized |
| `speech` | 27 | 157 | 0 | 0 | Media and live |
| `workers-ai-run` | 2 | 150 | 1 | 65 | Specialized |
| `transcriptions` | 38 | 144 | 0 | 0 | Media and live |
| `systemone` | 34 | 135 | 0 | 0 | Utility |
| `generate-content` | 10 | 105 | 81 | 24 | Foundation |
| `interactions` | 4 | 63 | 47 | 7 | Specialized |
| `decisions` | 7 | 39 | 2 | 0 | Utility |
| `realtime` | 8 | 35 | 0 | 0 | Media and live |
| `invoke-model` | 1 | 31 | 2 | 16 | Specialized |
| `cohere-chat` | 1 | 19 | 19 | 0 | Specialized |
| `bidi-generate-content` | 2 | 18 | 0 | 0 | Media and live |
| `live` | 5 | 12 | 0 | 0 | Media and live |
| `ocr` | 6 | 11 | 11 | 0 | Utility |
| `start-async-invoke` | 1 | 3 | 0 | 0 | Media and live |
| `embed-content` | 2 | 3 | 0 | 0 | Utility |
| `gemini-decisions` | 2 | 3 | 0 | 0 | Utility |
| `predict` | 1 | 3 | 0 | 0 | Media and live |
| `invoke-model-with-bidirectional-stream` | 1 | 2 | 0 | 0 | Media and live |
| `moderations` | 2 | 2 | 2 | 0 | Utility |
| `fim` | 1 | 2 | 2 | 0 | Utility |
| `live-interactions` | 1 | 2 | 0 | 0 | Media and live |
| `contextualized-embeddings` | 1 | 2 | 0 | 0 | Utility |

## Per-ID starting queue

Feeds **both**, **v1** or **v2** indicate membership. v1 SDK abbreviations omit the `@ai-sdk/` prefix. Counts in the second half are v2 only. **Tools** counts chat records declaring `capabilities.tools.supported`. **All routes** includes every task type. An empty v2 entry means there is no match by ID. Do not infer that a renamed or superseded route is safe to substitute.

| ID | Feeds | v1 SDK hint | Chat | Tools | Image | All routes |
| --- | --- | --- | --- | --- | --- | --- |
| `302ai` | both | openai-compatible | 140 | 139 | 3 | chat-completions, generate-content, messages |
| `abacus` | both | openai-compatible | 87 | 87 | 2 | chat-completions |
| `abliteratedllm` | both | openai-compatible | 16 | 16 | 0 | chat-completions, messages, responses |
| `abliteration-ai` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `above` | both | openai-compatible | 10 | 10 | 0 | chat-completions |
| `adaption` | both | openai-compatible | 7 | 7 | 0 | chat-completions |
| `adzuki` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `agentrouter` | both | openai-compatible | 5 | 5 | 0 | chat-completions, messages, responses |
| `agnes` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `ai-router` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `aiand` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `aigrow` | both | openai-compatible | 19 | 19 | 5 | chat-completions, images, messages, videos |
| `aihubmix` | both | @aihubmix/ai-sdk-provider | 143 | 143 | 11 | chat-completions, generate-content, images, messages |
| `aimlapi` | both | openai-compatible | 136 | 116 | 1 | chat-completions |
| `ainetcafe` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `aipg` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `aistupidlevel` | both | openai-compatible | 10 | 10 | 0 | chat-completions |
| `aixy` | both | openai-compatible | 24 | 24 | 0 | chat-completions, messages, responses |
| `aki-io` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `alibaba` | both | openai-compatible | 62 | 55 | 11 | chat-completions, embeddings, images, messages, responses, speech, systemone, transcriptions, videos |
| `alibaba-cn` | both | openai-compatible | 81 | 76 | 8 | chat-completions, embeddings, images, messages, responses, systemone, videos |
| `alibaba-coding-plan` | both | openai-compatible | 6 | 6 | 0 | chat-completions, messages |
| `alibaba-coding-plan-cn` | both | openai-compatible | 6 | 6 | 0 | chat-completions, messages |
| `alibaba-token-plan` | both | openai-compatible | 25 | 25 | 5 | chat-completions, images, messages, responses, speech, systemone, transcriptions, videos |
| `alibaba-token-plan-cn` | both | openai-compatible | 25 | 25 | 5 | chat-completions, images, messages, responses, speech, systemone, transcriptions, videos |
| `amazon-bedrock` | both | amazon-bedrock | 217 | 210 | 16 | chat-completions, converse, invoke-model, invoke-model-with-bidirectional-stream, messages, responses, start-async-invoke |
| `ambient` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `amd` | both | openai-compatible | 13 | 13 | 0 | chat-completions, speech, systemone |
| `amd-tokenlab` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `anonrouter` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `anthropic` | both | anthropic | 18 | 18 | 0 | chat-completions, messages |
| `anyapi` | both | openai-compatible | 30 | 28 | 0 | chat-completions |
| `apiko` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages |
| `arcee` | both | openai-compatible | 10 | 10 | 0 | chat-completions |
| `atomic-chat` | both | openai-compatible | 5 | 3 | 0 | chat-completions |
| `augure` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `auriko` | both | openai-compatible | 15 | 15 | 0 | chat-completions |
| `autarcho` | both | openai-compatible | 1 | 0 | 0 | chat-completions |
| `azure` | both | azure | 101 | 91 | 11 | chat-completions, decisions, embeddings, images, live, messages, responses, systemone |
| `azure-cognitive-services` | v1 | azure | — | — | — | — |
| `bailing` | both | openai-compatible | 5 | 5 | 2 | chat-completions, images, messages |
| `baseten` | both | openai-compatible | 21 | 21 | 0 | chat-completions, messages, responses, systemone |
| `bee` | both | openai-compatible | 6 | 5 | 0 | chat-completions |
| `berget` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `blueclaw` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `bothub` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `boundless` | both | openai-compatible | 20 | 20 | 0 | chat-completions |
| `bumo` | both | openai-compatible | 20 | 20 | 0 | chat-completions |
| `butler` | v2 | — | 0 | 0 | 0 | decisions, systemone |
| `byteplus` | both | openai-compatible | 17 | 17 | 0 | chat-completions, videos |
| `cedarllm` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `cerebras` | both | cerebras | 3 | 3 | 0 | chat-completions |
| `cheapaimodel` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `cheapest-token` | both | openai-compatible | 19 | 19 | 0 | chat-completions |
| `cheapllm` | both | openai-compatible | 2 | 2 | 0 | chat-completions, messages |
| `chutes` | both | openai-compatible | 41 | 41 | 0 | chat-completions |
| `claudinio` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages |
| `cline-pass` | both | openai-compatible | 19 | 19 | 0 | chat-completions |
| `cloudcode` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `cloudferro-sherlock` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `cloudflare-ai-gateway` | both | ai-gateway-provider | 84 | 84 | 59 | chat-completions, messages, responses, workers-ai-run |
| `cloudflare-workers-ai` | both | openai-compatible | 19 | 14 | 6 | chat-completions, embeddings, responses, workers-ai-run |
| `cohere` | both | cohere | 19 | 14 | 0 | chat-completions, cohere-chat, embeddings, transcriptions |
| `commandcode` | both | openai-compatible | 91 | 91 | 0 | chat-completions, messages |
| `concentrate` | both | openai | 173 | 168 | 0 | embeddings, messages, responses, systemone |
| `confidential-ai` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `coralbricks` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `cortecs` | both | openai-compatible | 115 | 110 | 0 | chat-completions |
| `crossmodel` | both | openai-compatible | 59 | 59 | 0 | chat-completions |
| `crusoe` | both | openai-compatible | 18 | 18 | 0 | chat-completions |
| `daoxe` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `databricks` | both | openai-compatible | 70 | 70 | 3 | chat-completions, embeddings, generate-content, images, messages, responses |
| `decisionmodels` | v2 | — | 0 | 0 | 0 | systemone |
| `deepinfra` | both | deepinfra | 81 | 78 | 2 | chat-completions, embeddings, images, systemone, transcriptions, videos |
| `deepseek` | both | openai-compatible | 4 | 4 | 0 | chat-completions, messages, responses |
| `digitalocean` | both | openai-compatible | 75 | 75 | 5 | chat-completions, embeddings, images, messages, responses, speech, systemone, videos |
| `dinference` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `dothoosh` | both | openai-compatible | 16 | 16 | 0 | chat-completions, messages, responses |
| `doubleword` | both | openai-compatible | 17 | 17 | 0 | chat-completions, embeddings |
| `drun` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `ebcloud` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `echo` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `edenai` | both | openai-compatible | 266 | 247 | 8 | chat-completions, images |
| `elevenlabs` | v2 | — | 0 | 0 | 0 | speech, transcriptions |
| `empiriolabs` | both | openai-compatible | 83 | 80 | 0 | chat-completions |
| `engy` | both | openai-compatible | 14 | 14 | 0 | chat-completions |
| `entrim` | both | openai-compatible | 8 | 8 | 0 | chat-completions, embeddings |
| `evroc` | both | openai-compatible | 9 | 9 | 0 | chat-completions, embeddings, transcriptions |
| `ezkielyna` | both | openai-compatible | 16 | 16 | 0 | chat-completions |
| `fastrouter` | both | openai-compatible | 67 | 67 | 5 | chat-completions, images, realtime, videos |
| `fiftyx` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `fireworks-ai` | both | openai-compatible | 75 | 75 | 0 | chat-completions, embeddings, messages, responses, systemone |
| `fortytwo` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `freemodel` | both | anthropic | 5 | 5 | 0 | messages |
| `frequency` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `friendli` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `frogbot` | both | openai-compatible | 46 | 46 | 0 | chat-completions |
| `gisoo` | both | openai-compatible | 16 | 16 | 0 | chat-completions |
| `github-copilot` | both | openai-compatible | 32 | 32 | 1 | chat-completions, images, messages, responses |
| `gitlab` | both | gitlab-ai-provider | 29 | 29 | 0 | chat-completions, messages, responses |
| `gmicloud` | both | openai-compatible | 17 | 17 | 0 | chat-completions |
| `gnani` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `google` | both | google | 25 | 25 | 6 | bidi-generate-content, chat-completions, embed-content, embeddings, gemini-decisions, generate-content, images, interactions, live-interactions, speech, transcriptions, videos |
| `google-vertex` | both | google-vertex | 50 | 49 | 6 | bidi-generate-content, chat-completions, embed-content, gemini-decisions, generate-content, images, interactions, messages, ocr, predict, responses, speech, transcriptions, videos |
| `google-vertex-anthropic` | v1 | google-vertex/anthropic | — | — | — | — |
| `graphn` | both | openai-compatible | 7 | 7 | 0 | chat-completions |
| `greenpt` | both | openai-compatible | 47 | 47 | 0 | chat-completions, systemone, transcriptions |
| `groq` | both | groq | 7 | 4 | 0 | chat-completions, responses, speech, transcriptions |
| `helicone` | both | openai-compatible | 89 | 72 | 0 | chat-completions |
| `hetzner` | both | openai-compatible | 4 | 4 | 0 | chat-completions, messages, responses |
| `hopper` | both | openai-compatible | 2 | 2 | 0 | chat-completions, messages |
| `hostinger-router` | both | openai-compatible | 7 | 7 | 0 | chat-completions |
| `hpc-ai` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `huawei-maas` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `hubris` | both | openai-compatible | 16 | 16 | 0 | chat-completions |
| `huggingface` | both | openai-compatible | 110 | 95 | 0 | chat-completions, embeddings, responses |
| `humain` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `hyper` | both | openai-compatible | 27 | 27 | 0 | chat-completions |
| `impossibl` | both | openai-compatible | 67 | 67 | 0 | chat-completions |
| `inception` | both | openai-compatible | 4 | 3 | 0 | chat-completions, systemone |
| `inceptron` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `inco` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `infer` | both | openai | 30 | 30 | 0 | responses |
| `inferall` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `inference` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `inference-coop` | both | openai-compatible | 12 | 12 | 1 | chat-completions, images, transcriptions |
| `inferenceapis` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `inferris` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `infersia` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `inferx` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `infomaniak` | both | openai-compatible | 8 | 8 | 0 | chat-completions, embeddings |
| `io-net` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `isoquant` | both | openai-compatible | 2 | 2 | 0 | chat-completions, messages, responses |
| `iteracompute` | both | openai-compatible | 22 | 22 | 0 | chat-completions |
| `jalapeno` | both | openai-compatible | 17 | 17 | 0 | chat-completions |
| `jiekou` | both | openai-compatible | 38 | 35 | 0 | chat-completions |
| `joingonka` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `jzstoken` | both | openai-compatible | 22 | 22 | 0 | chat-completions |
| `keln` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `kenari` | both | openai-compatible | 71 | 71 | 17 | chat-completions, images, transcriptions, videos |
| `kilo` | both | openai-compatible | 466 | 424 | 9 | chat-completions |
| `kimchi` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `kimi-code-plan-cn` | both | openai-compatible | 7 | 7 | 0 | chat-completions, messages, responses |
| `kimi-code-plan-global` | both | openai-compatible | 7 | 7 | 0 | chat-completions, messages, responses |
| `kitani` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `klavo` | both | openai-compatible | 10 | 10 | 0 | chat-completions |
| `klingai` | v2 | — | 0 | 0 | 4 | images, videos |
| `klokintegration` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `korouter` | both | openai-compatible | 19 | 19 | 0 | chat-completions |
| `kosmik` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `kuae-cloud-coding-plan` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `kunavo` | both | openai-compatible | 23 | 23 | 0 | chat-completions, messages, responses |
| `liquid` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `lithosai` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `llmgateway` | both | openai-compatible | 239 | 232 | 0 | chat-completions, realtime |
| `llmgateway-providers` | both | openai-compatible | 575 | 557 | 0 | chat-completions, realtime |
| `llmtr` | both | openai-compatible | 23 | 19 | 0 | chat-completions |
| `lmstudio` | both | openai-compatible | 3 | 3 | 0 | chat-completions, responses |
| `logits` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `longcat` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `lowrouter` | both | openai-compatible | 54 | 54 | 0 | chat-completions |
| `lucidquery` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `lyceum` | both | openai-compatible | 12 | 12 | 0 | chat-completions, embeddings |
| `lynkr` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `mallard` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `meganova` | both | openai-compatible | 18 | 17 | 0 | chat-completions |
| `melious` | both | openai-compatible | 10 | 10 | 0 | chat-completions, systemone |
| `meragpt` | both | openai-compatible | 1 | 0 | 0 | chat-completions, systemone |
| `merge-gateway` | both | merge-gateway-ai-sdk-provider | 220 | 190 | 3 | chat-completions, embeddings, live, transcriptions |
| `meta` | both | openai | 6 | 6 | 2 | chat-completions, images, messages, responses, videos |
| `minimax` | both | anthropic | 11 | 11 | 4 | chat-completions, images, messages, responses, speech, transcriptions, videos |
| `minimax-cn` | both | anthropic | 11 | 11 | 4 | chat-completions, images, messages, responses, speech, transcriptions, videos |
| `minimax-cn-coding-plan` | both | anthropic | 11 | 11 | 2 | chat-completions, images, messages, responses, speech, transcriptions, videos |
| `minimax-coding-plan` | both | anthropic | 11 | 11 | 2 | chat-completions, images, messages, responses, speech, transcriptions, videos |
| `mistral` | both | mistral | 27 | 24 | 0 | chat-completions, embeddings, fim, moderations, ocr, realtime, speech, transcriptions |
| `mixlayer` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `moark` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `modal` | both | openai-compatible | 10 | 10 | 0 | chat-completions, messages, responses |
| `model-oracle-ai` | both | openai-compatible | 14 | 14 | 0 | chat-completions |
| `modelis` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `modelscope` | both | openai-compatible | 5 | 5 | 0 | chat-completions, responses |
| `modular` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `moneo` | both | openai-compatible | 13 | 12 | 0 | chat-completions |
| `moonshotai` | both | openai-compatible | 6 | 6 | 0 | chat-completions, messages, responses |
| `moonshotai-cn` | both | openai-compatible | 6 | 6 | 0 | chat-completions, messages, responses |
| `morph` | both | openai-compatible | 16 | 13 | 0 | chat-completions, messages, realtime, systemone, transcriptions |
| `munito` | both | openai-compatible | 15 | 10 | 0 | chat-completions, decisions, embeddings, messages, ocr, responses, systemone |
| `munito-eu` | both | openai-compatible | 15 | 10 | 0 | chat-completions, decisions, embeddings, messages, ocr, responses, systemone |
| `nan` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `nano-gpt` | both | openai-compatible | 604 | 501 | 1 | chat-completions |
| `nearai` | both | openai-compatible | 57 | 57 | 1 | chat-completions, embeddings, images, systemone, transcriptions |
| `nebius` | both | openai-compatible | 24 | 24 | 0 | chat-completions, embeddings, responses |
| `neon` | both | openai-compatible | 57 | 57 | 0 | chat-completions, embeddings, generate-content, messages, responses |
| `neosmith` | both | openai | 4 | 4 | 0 | responses |
| `neuralwatt` | both | openai-compatible | 23 | 23 | 0 | chat-completions |
| `nodecode` | both | openai-compatible | 1 | 1 | 0 | chat-completions, messages, responses |
| `nokeep` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `nova` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `novita-ai` | both | openai-compatible | 75 | 65 | 0 | chat-completions, embeddings, messages, responses |
| `nvidia` | both | openai-compatible | 19 | 13 | 4 | chat-completions, embeddings, images, systemone |
| `oathbreaker` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `obscurify` | both | openai-compatible | 15 | 15 | 0 | chat-completions |
| `oci` | both | openai-compatible | 10 | 7 | 0 | chat-completions, speech |
| `ofox` | both | openai-compatible | 107 | 107 | 4 | chat-completions, embeddings, generate-content, images, messages, responses, videos |
| `ollama-cloud` | both | openai-compatible | 32 | 32 | 0 | chat-completions, messages, responses, systemone |
| `openai` | both | openai | 45 | 43 | 5 | chat-completions, decisions, embeddings, images, live, moderations, realtime, responses, speech, transcriptions |
| `openai-chatgpt` | v2 | — | 9 | 9 | 0 | responses |
| `openai-codex` | v2 | — | 9 | 9 | 1 | images, responses |
| `opencode` | both | openai-compatible | 166 | 166 | 7 | chat-completions, embeddings, generate-content, images, interactions, live, messages, responses, speech, systemone, transcriptions, videos |
| `opencode-go` | both | openai-compatible | 56 | 56 | 0 | chat-completions, embeddings, generate-content, interactions, messages, responses, systemone |
| `openreason` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `openrouter` | both | @openrouter/ai-sdk-provider | 374 | 334 | 70 | chat-completions, embeddings, images, messages, responses, speech, systemone, transcriptions, videos |
| `opper` | both | openai-compatible | 54 | 51 | 0 | chat-completions |
| `orcarouter` | both | openai-compatible | 146 | 144 | 0 | chat-completions |
| `outerlabs` | both | openai-compatible | 18 | 18 | 0 | chat-completions, messages |
| `ovhcloud` | both | openai-compatible | 19 | 15 | 0 | chat-completions |
| `paraloncloud` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `pareto` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `pendra` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `perplexity` | both | perplexity | 4 | 0 | 0 | chat-completions |
| `perplexity-agent` | both | openai | 52 | 51 | 0 | contextualized-embeddings, embeddings, responses, systemone |
| `phala` | both | openai-compatible | 33 | 29 | 0 | chat-completions, systemone |
| `phase` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `pioneer` | both | openai-compatible | 12 | 2 | 0 | chat-completions |
| `poe` | both | openai-compatible | 106 | 105 | 18 | chat-completions, videos |
| `poolside` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `powerspring` | both | openai-compatible | 8 | 8 | 0 | chat-completions, messages |
| `primalabs` | both | openai-compatible | 6 | 6 | 0 | chat-completions, messages, responses |
| `prime` | both | openai-compatible | 77 | 77 | 0 | chat-completions |
| `privatemode-ai` | both | openai-compatible | 7 | 6 | 0 | chat-completions, embeddings, transcriptions |
| `proxystacks` | both | openai-compatible | 21 | 21 | 0 | chat-completions |
| `qihang-ai` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `qiniu-ai` | both | openai-compatible | 44 | 43 | 0 | chat-completions, videos |
| `qvac` | both | @qvac/ai-sdk-provider | 18 | 18 | 0 | chat-completions |
| `rayline` | both | anthropic | 2 | 2 | 0 | messages |
| `reflection` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `refuseless` | both | openai-compatible | 5 | 5 | 0 | chat-completions, responses |
| `regolo-ai` | both | openai-compatible | 13 | 12 | 1 | chat-completions, embeddings, images, transcriptions |
| `requesty` | both | openai-compatible | 211 | 211 | 2 | chat-completions |
| `respan` | both | openai-compatible | 24 | 24 | 0 | chat-completions |
| `routing-run` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `ruapi` | both | openai-compatible | 10 | 10 | 0 | chat-completions, messages |
| `runcrate` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `runinfra` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `sagg` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `sakana` | both | openai-compatible | 6 | 6 | 0 | chat-completions, responses |
| `salad-cloud` | both | @saladtechnologies-oss/ai-sdk-provider | 1 | 1 | 0 | chat-completions |
| `sambanova` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `sandbase` | both | openai-compatible | 10 | 10 | 0 | chat-completions, responses |
| `sap-ai-core` | both | @jerome-benoit/sap-ai-provider | 39 | 35 | 0 | chat-completions, embeddings |
| `sarvam` | both | openai-compatible | 9 | 9 | 0 | chat-completions, embeddings, responses, systemone |
| `saygm` | both | openai-compatible | 71 | 71 | 5 | chat-completions, generate-content, messages, responses |
| `scaleway` | both | openai-compatible | 14 | 13 | 0 | chat-completions, embeddings, transcriptions |
| `scnet-token-plan` | both | openai-compatible | 19 | 19 | 0 | chat-completions |
| `scx-ai` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `sensenova` | both | openai-compatible | 7 | 7 | 0 | chat-completions |
| `siliconflow` | both | openai-compatible | 57 | 54 | 0 | chat-completions |
| `siliconflow-cn` | both | openai-compatible | 39 | 37 | 0 | chat-completions |
| `snowflake-cortex` | both | openai-compatible | 25 | 22 | 0 | chat-completions, messages |
| `sokkan` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `sparrowcodes` | both | openai-compatible | 19 | 19 | 0 | chat-completions |
| `stackit` | both | openai-compatible | 5 | 5 | 0 | chat-completions, embeddings |
| `standardcompute` | both | openai-compatible | 36 | 36 | 0 | chat-completions |
| `steadyrouter` | both | openai-compatible | 28 | 28 | 9 | chat-completions, images, videos |
| `stepfun` | both | openai-compatible | 9 | 8 | 0 | chat-completions, messages, responses, speech, transcriptions |
| `stepfun-ai` | both | openai-compatible | 9 | 8 | 0 | chat-completions, messages, responses, speech, transcriptions |
| `stepfun-ai-step-plan` | both | openai-compatible | 5 | 5 | 0 | chat-completions, messages, speech, transcriptions |
| `stepfun-step-plan` | both | openai-compatible | 6 | 5 | 0 | chat-completions, messages, speech, transcriptions |
| `stepping-stone` | both | openai-compatible | 13 | 10 | 0 | chat-completions, embeddings, transcriptions |
| `subconscious` | both | anthropic | 2 | 2 | 0 | messages |
| `submodel` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `subq` | both | openai-compatible | 2 | 2 | 0 | chat-completions, responses, systemone |
| `superbot-gg` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `synthetic` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `synthorai` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `teamorouter` | both | openai-compatible | 10 | 10 | 0 | chat-completions, messages, responses |
| `teapot-router` | both | openai-compatible | 7 | 7 | 0 | chat-completions, messages |
| `tencent-coding-plan` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `tencent-token-plan` | both | openai-compatible | 26 | 26 | 0 | chat-completions |
| `tencent-token-plan-intl` | both | openai-compatible | 18 | 18 | 0 | chat-completions |
| `tencent-tokenhub` | both | openai-compatible | 34 | 31 | 0 | chat-completions, embeddings |
| `tensorx` | both | openai-compatible | 28 | 28 | 0 | chat-completions |
| `tenstorrent` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `the-grid-ai` | both | openai-compatible | 17 | 17 | 0 | chat-completions |
| `therouter` | both | openai-compatible | 2 | 2 | 0 | chat-completions |
| `thinkingmachines` | both | anthropic | 43 | 41 | 0 | chat-completions, messages |
| `tinfoil` | both | openai-compatible | 10 | 9 | 0 | chat-completions, decisions, embeddings |
| `toapis` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `togetherai` | both | togetherai | 22 | 22 | 0 | chat-completions, messages, responses |
| `tokengo` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `tokenharbor` | both | openai-compatible | 98 | 98 | 0 | chat-completions |
| `tokenify` | both | openai-compatible | 5 | 5 | 0 | chat-completions |
| `tokenlab` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `tokenrouter` | both | openai-compatible | 119 | 119 | 14 | chat-completions, messages, systemone |
| `tokenwatt` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `trustedrouter` | both | openai-compatible | 246 | 246 | 1 | chat-completions, images |
| `trustedtokens` | both | openai-compatible | 14 | 14 | 0 | chat-completions |
| `turion` | v2 | — | 0 | 0 | 0 | systemone |
| `typesafe` | v2 | — | 0 | 0 | 0 | systemone |
| `umans-ai` | both | openai-compatible | 11 | 11 | 0 | chat-completions |
| `umans-ai-coding-plan` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `unbiased` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `uncensuredai` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `unorouter` | both | openai-compatible | 14 | 14 | 0 | chat-completions |
| `unrestricted` | both | openai-compatible | 6 | 6 | 0 | chat-completions |
| `uplinkswitch` | both | openai-compatible | 12 | 12 | 0 | chat-completions |
| `upstage` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `vancine` | both | openai-compatible | 8 | 8 | 0 | chat-completions |
| `venice` | both | venice-ai-sdk-provider | 139 | 138 | 0 | chat-completions, responses |
| `vercel` | both | gateway | 282 | 268 | 51 | chat-completions, decisions, embeddings, images, live, messages, realtime, responses, speech, transcriptions, videos |
| `verda` | both | openai-compatible | 4 | 4 | 0 | chat-completions |
| `vispark` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `vivgrid` | both | openai | 34 | 34 | 0 | chat-completions, messages, responses, systemone |
| `volcengine` | both | openai-compatible | 24 | 23 | 0 | chat-completions, embeddings, responses, videos |
| `volcengine-coding-plan` | both | openai-compatible | 17 | 17 | 0 | chat-completions, embeddings |
| `vultr` | both | openai-compatible | 9 | 8 | 0 | chat-completions |
| `wafer.ai` | both | openai-compatible | 16 | 16 | 0 | chat-completions |
| `wallaby` | both | openai-compatible | 3 | 3 | 0 | chat-completions |
| `wally` | both | openai-compatible | 9 | 9 | 0 | chat-completions |
| `wandb` | both | openai-compatible | 24 | 24 | 0 | chat-completions |
| `watsonx` | both | watsonx-ai-provider | 5 | 5 | 0 | chat-completions, embeddings |
| `watt` | both | openai-compatible | 18 | 18 | 0 | chat-completions |
| `xai` | both | xai | 7 | 6 | 2 | chat-completions, images, realtime, responses, speech, transcriptions, videos |
| `xiaomi` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `xiaomi-token-plan-ams` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `xiaomi-token-plan-cn` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `xiaomi-token-plan-sgp` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `xpersona` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `xxapi` | both | openai-compatible | 16 | 16 | 0 | messages, responses |
| `zai` | both | openai-compatible | 25 | 24 | 2 | chat-completions, images, messages, ocr, responses, transcriptions, videos |
| `zai-coding-plan` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `zeldoc` | both | openai-compatible | 1 | 1 | 0 | chat-completions |
| `zenifra` | both | openai-compatible | 13 | 13 | 0 | chat-completions |
| `zenmux` | both | openai-compatible | 96 | 96 | 1 | chat-completions, images, messages, responses, speech, transcriptions |
| `zerogpu` | both | openai-compatible | 9 | 9 | 0 | chat-completions, embeddings, speech, transcriptions |
| `zhipuai` | both | openai-compatible | 22 | 21 | 2 | chat-completions, embeddings, images, messages, ocr, responses, speech, transcriptions, videos |
| `zhipuai-coding-plan` | both | openai-compatible | 3 | 3 | 0 | chat-completions, messages, responses |
| `zro` | both | openai-compatible | 5 | 5 | 0 | chat-completions |

## Maintaining the ledger

At each catalog update retain input digest, schema, query, fetch date, license and adapter revision. Record added, renamed, changed and disappeared IDs, endpoint origin changes and capability regressions. Keep old IDs pinned until the owner confirms migration. Recompute route counts after filtering malformed rows and report quarantined records separately. Keep the evidence table keyed by provider, account type, API, model revision, host class and feature, independent of feed labels. Count measured coverage against a dated denominator. Include all failures and untested rows.

## P05 implementation cross-reference

The original counts above remain the pinned planning snapshot. The [machine-readable queue](../providers/catalog/index.tsv) covers all 338 IDs. A partial mapping means the ledger names a candidate chat protocol. It gives no assurance that any specific combination of model, headers, account, price, SDK behavior or context window works live. The two unresolved v1-only strings stay distinct. The two opt-in OpenAI lists stay blocked pending a supported sign-in mechanism. See [the provider guide](../docs/provider-guide.md) for the protocol subsets and [the separate plugin list](../providers/catalog/plugins.tsv) for gateway and account-specific exceptions.
