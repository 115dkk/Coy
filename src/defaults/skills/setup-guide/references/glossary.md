# Glossary

Read this to answer a concept question. Answer in a sentence or two from the
matching entry, then stop. Use the user's words for things; the Korean ones that
the app shows are in brackets.

- Task or conversation (작업, 대화): one piece of work with Coy, started with
  "New task" (새 작업). It keeps its messages, its model and what it has
  changed. An archived one is out of the list and can be brought back.
- Lead: the model that the user talks to. It does the work itself or hands
  parts of it to agents.
- Agent (에이전트): a helper such as Worker or Reviewer that takes on part of a
  task, works on it separately and reports back. Users add their own on the page
  Agents. Built-in ones serve Coy itself: Web Search looks things up, Explore
  searches code, the Maintainer names conversations and keeps memory tidy.
- Project: the folder that a task works in. Its instructions and memories go
  with the task.
- Task folder (작업 폴더): a copy of the project (a Git worktree) for one task, so that
  several can work at the same time without getting in each other's way.
- Context (컨텍스트): what the model has before it when it answers. It fills up
  as a conversation grows. Compacting (압축) replaces what is old by a summary.
- Prompt cache (프롬프트 캐시): the provider keeps what it has read for a while, and reading it
  again is cheaper. After a longer break it is gone, and the next message costs
  more.
- Effort (추론 강도): how long a model thinks before it answers. More takes longer and uses
  more of the limit.
- Auto mode (자동 모드): a model of the user's choice judges each tool call by
  the user's rules, instead of a question before each one.
- Command permissions (명령어 권한): commands that always run without a question, and commands
  that never run.
- Approval: when a tool needs permission it waits in the conversation until the
  user allows or declines it.
- Ultracode (울트라코드): Coy writes a script that has many agents work on one
  task. It uses many tokens.
- Goal (목표): Coy goes on with a task by itself until the goal is reached.
- Skill (스킬): instructions for one kind of work, read when they are needed or
  called with `/`.
- Plugin (플러그인): a folder that brings skills, MCP servers and hooks
  together, from a marketplace or an address.
- MCP server: connects Coy to another service or program, such as Notion or a
  database, and gives it tools for that.
- Automation (자동화): something that Coy does at a time or when another program
  calls (`save_automation`, `open automations`).
- Phone (휴대폰): the Android app shows the conversations of this computer and goes on
  with them. It is paired on the page Phone.
