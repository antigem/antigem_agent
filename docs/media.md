# Images in the standalone CLI

Use the default desktop build or enable the `media` feature explicitly. A text-only profile can use a separate image profile. The [sample](../examples/images.json) has a reserved endpoint, a fictional model and illustrative prices. Supported provider shapes are covered by synthetic fixtures only. The CLI makes no discovery requests.

## Local work

Create a new private session, or use an existing session ID. Keep the private state directory outside the project, owned by your account and mode 0700 on Linux. The commands below have no upload step. Substitute the printed session and artifact IDs for `SESSION` and `IMAGE`.

```sh
antigem media new PRIVATE
antigem media import PRIVATE SESSION source.png '{"max_side":1024}'
antigem media import PRIVATE SESSION source.png '{"crop":[0,0,320,200],"cover":[12,8,90,25]}'
antigem media mask PRIVATE SESSION mask.png
antigem media thumbnail PRIVATE SESSION IMAGE 128
antigem media preview PRIVATE SESSION IMAGE
antigem media save PRIVATE SESSION IMAGE inspected.png confirm
antigem media plan PRIVATE SESSION examples/images.json examples/generate.json
```

The file picker accepts an explicitly selected regular file. Import recognizes noninterlaced static PNG and supported sequential grayscale or RGB JPEG. It checks compressed length, dimensions, total pixels, decoder slots and working memory. EXIF orientation is applied before cropping. The result is a new private RGBA PNG. Source metadata is dropped. Input bytes and generated images stay outside the event stream. A text filter cannot remove sensitive information visible in the pixels.

Both rectangles use `[x,y,width,height]`. Crop coordinates refer to oriented input. The optional black cover refers to the output after scaling. Omitting the transform preserves geometry within the limits. For a large input, choose a smaller maximum side. The preview command shows a local text sample. Save the exact derivative to inspect its pixels before sharing. Saving requires a new PNG filename and refuses to overwrite an existing file. A thumbnail is a separate reference that can be released with `media release PRIVATE SESSION IMAGE`. A retained chat attachment remains owned by that conversation.

The compressed file limit is 8 MiB. Balanced defaults allow 32 million source pixels, 16,384 pixels on either side, a 6 MiB decoded preview and one concurrent decoder. Row-wise PNG sampling can produce a preview larger than a small thumbnail without retaining every source pixel. Some JPEG geometries or operations may require more memory than available. A refusal is explicit.

## User-authorized transfers

Use `antigem media run PRIVATE SESSION IMAGE_PROFILE REQUEST` in an interactive terminal. Check the model, account, endpoint, costs, prompt, image and mask references and the local sample. Enter `transfer` only to authorize that specific operation. The one-shot decision expires after five minutes. `stop`, `wait`, `retry` and `off` control the active request. The synthetic example request is [generate.json](../examples/generate.json). Give every new operation a fresh ID. A repeated ID cannot silently regenerate an image.

- Select `generate`, `edit` or `vision` from a specific model's action list. An edit or vision request needs a `source` ID. An optional edit `mask` must have identical dimensions and at least one fully transparent pixel.
- The `images` route uses [direct generation and multipart edits](https://developers.openai.com/api/docs/guides/image-generation). Use a full URL or the `{operation}` path component for `generations` and `edits`. Configure size, quality, transparency and zero to three partial images only when supported. Multi-image output is limited to four and requires a non-streaming request.
- The `gemini` route uses [GenerateContent parts](https://ai.google.dev/gemini-api/docs/image-generation), with a `{model}` path slot and the chosen action. The `chat_vision` format supports one image in a vision-capable Chat Completions request. Neither enables tools in the vision response.
- The optional `hosted` route requires a named parent, a dedicated [image generation tool](https://developers.openai.com/api/docs/guides/tools-image-generation), prior authorization and a one-tool-call limit. Enable only where that limit and the declared cost are enforceable. The CLI cannot impose an external billing cap. Unsupported hosted tool configurations are refused.
- For each model, configure the all-in quote per image, including expected preview or host-model costs. Amounts are millionths of the selected currency. The total must fit `max_micros`. The quote and any reported charge are distinct. An absent charge is unknown. The application uses local receipt identities and never promises cancellation of accepted remote work.

Use `antigem code PROFILE ROOT PRIVATE --images IMAGE_PROFILE` to expose the selected operations in a coding session. A separate policy file can precede `--images`. The media profile has its own endpoint and credential handle. The session presents an approval for each image action. The next text request can carry an approved artifact handle, selected vision answer and receipt summary. No image is saved to the project automatically. Omit the flag to disable image actions.

## Interrupted operations

Inspect `antigem media receipt PRIVATE SESSION REQUEST_ID`. Keep the journal if a receipt is uncertain. Do not repeat an ambiguous submission.

A compatible `async` endpoint can accept a JSON object with model, prompt and client_request_id and return a job_id, state and optional billed and charged_micros values. Set a separate `status_endpoint` accepting a POST with just job_id. A completed reply carries `data` entries with `b64_json`. `media poll PRIVATE SESSION IMAGE_PROFILE REQUEST_ID` reviews a status lookup under the exact original profile and account. It never submits the original prompt. The ledger limits polls, preserves reported charges and rejects completed-job replay. Other provider shapes require their own status adapter.

Run `cargo sim phase P07` for the offline media suite. Build the workspace in debug mode and run `python3 sim/media_terminal.py` to exercise a text-model proposal and independent image authorization in a pseudo-terminal.
