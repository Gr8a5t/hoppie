# Agent plumbing

## Pending requests

Represent every wait for a person, including a confirmation, as a pending request with an ID and a one-shot channel. Use standard-library channels and synchronous waits to keep this path free of an async runtime. Voice and card clicks answer the same request ID. The first answer claims the response channel and cancels the other path.

## Tool progress and results

Tools can emit progress events to the bubble while they run. Queue background results by result ID. Deliver each result to the model exactly once when assembling the next turn's input, then consume it from the queue.

## Untrusted data and authorization

Mark content from web pages, emails, and files as untrusted data in the prompt. Keep it separate from the instruction sections.

For any action with side effects, run a separate model call with tools disabled. Give the check the proposed action and the user's own words. Require it to return a verbatim quote that authorizes that action, and have code verify the quote appears in the actual user message before proceeding. Apply the safety gate and its confirmation rules to the same proposed action. The authorization check borrows from Gary, an MIT-licensed project.

## Bubble states and scope

Phase 3 adds `waiting` for a pending request that needs the user's answer and `error` for an agent failure. Subagents, child sessions, and a process registry are deferred beyond v1.
