# Glossary

Use the user's words. Korean labels are in brackets.

- Task or conversation (작업, 대화): New task (새 작업) starts a piece of work.
  It keeps its messages, model and changes. Archiving hides it until restored.
- Lead: the model you talk to. It works alone or hands parts to agents.
- Agent (에이전트): a helper like Worker or Reviewer that works separately and
  reports back. Add your own in Agents. Web Search looks things up, Explore
  searches code and Maintainer names conversations and tends memory.
- Project: the folder a task works in, with its instructions and memories.
- Task folder (작업 폴더): a Git worktree, a separate copy of the project so
  tasks can run side by side.
- Context (컨텍스트): what the model sees when answering. As it fills up,
  compaction (압축) replaces older material with a summary.
- Prompt cache (프롬프트 캐시): the provider temporarily keeps what it read.
  Reading it again costs less until the cache expires.
- Effort (추론 강도): how long a model thinks. More takes longer and uses more
  of the limit.
- Auto mode (자동 모드): a model you choose judges tool calls by your rules
  instead of asking each time.
- Command permissions (명령어 권한): commands that run without asking or never run.
- Approval: a tool waits in the conversation until you allow or decline it.
- Ultracode (울트라코드): Coy scripts many agents to work on one task. This
  uses many tokens.
- Goal (목표): Coy keeps working on its own until it reaches the goal.
- Skill (스킬): instructions for a kind of work, read as needed or called with `/`.
- Plugin (플러그인): a folder of skills, MCP servers and hooks from a marketplace
  or address.
- MCP server: gives Coy tools to use a service or program like Notion or a database.
- Automation (자동화): work triggered by a schedule or an incoming webhook
  (`save_automation`). Open Automations for schedules (`open automations`).
- Phone (휴대폰): pair the Android app in Phone to see and continue this
  computer's conversations.
