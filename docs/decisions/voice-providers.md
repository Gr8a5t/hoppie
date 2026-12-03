# Voice providers

## Speech-to-text

Use Groq's `whisper-large-v3-turbo` through the OpenAI-compatible endpoint `https://api.groq.com/openai/v1/audio/transcriptions`.

Groq offers a free tier with no card required, strong transcription accuracy, and a simple HTTP upload. The free tier allows about 20 requests per minute, 2,000 requests per day, and 2 hours of audio per hour. It has no production SLA. Move to the paid tier before serving real users.

NVIDIA's hosted Whisper was rejected because its trial terms forbid production use, its documented API uses gRPC, and its limits are unclear.

## Text-to-speech

The provider is undecided. Piper is the local front-runner, pending the 2.0b benchmark. A cloud free tier is the fallback.

## Language model

The provider is undecided. The FreeModel gateway was considered for development with test data only. Real student content must never be sent to it.
