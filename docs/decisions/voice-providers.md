# Voice providers

## Speech-to-text

Use Groq's `whisper-large-v3-turbo` through the OpenAI-compatible endpoint `https://api.groq.com/openai/v1/audio/transcriptions`.

Groq offers a free tier with no card required, strong transcription accuracy, and a simple HTTP upload. The free tier allows about 20 requests per minute, 2,000 requests per day, and 2 hours of audio per hour. It has no production SLA. Move to the paid tier before serving real users.

NVIDIA's hosted Whisper was rejected because its trial terms forbid production use, its documented API uses gRPC, and its limits are unclear.

## Text-to-speech

**PROVISIONAL.** Use Groq Orpheus `canopylabs/orpheus-v1-english` through `https://api.groq.com/openai/v1/audio/speech`. The choice stays provisional until the owner confirms voice quality and latency in a manual test, accepts the model terms in the Groq console, and verifies the free-tier limits.

Each request accepts up to 200 characters. Speak replies sentence by sentence and split longer sentences into chunks that fit the limit.

Using Groq for both transcription and synthesis gives Hoppie one vendor and one API key. Cloud synthesis keeps the daemon small by avoiding a local model.

### Why Piper was rejected

The tested setup exceeded all three budgets, even in the best observed measurements. [Benchmark](tts-benchmark.md#recommendation)

| Metric | Budget | Best observed |
| --- | ---: | --- |
| Piper synthesis peak PSS | At most 100 MB | 172.76 MB in one short-sentence trial |
| First audio from cold launch | Under 500 ms | 905 ms in one short-sentence trial |
| Combined PSS while speaking | At most 340 MB | 397.05 MB during short-only playback |

The original MIT-licensed repository is archived. The active GPL-3.0 fork was recruiting maintainers at the time of the benchmark. The fastest tested voice, Ryan Low, lists a noncommercial dataset license (CC BY-NC-SA 4.0) in its model card. Shipping the runtime and model weights would require separate license review. [Maintenance and license notes](tts-benchmark.md#maintenance)

### Risks and mitigations

A Groq outage can interrupt both STT and TTS. Free-tier limits and the lack of a production SLA constrain availability. The 200-character limit can increase the number of requests needed for longer replies.

Keep separate `SttProvider` and `TtsProvider` traits so either service can be replaced independently. Keep one credential environment variable per provider in the daemon. The Groq implementations share `GROQ_API_KEY`. Deepgram Aura and Cartesia are untested TTS fallbacks.

## Language model

The provider is undecided. The FreeModel gateway was considered for development with test data only. Real student content must never be sent to it.
