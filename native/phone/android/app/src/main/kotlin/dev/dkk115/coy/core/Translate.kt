package dev.dkk115.coy.core

import dev.dkk115.coy.model.About
import dev.dkk115.coy.model.AgentProgress
import dev.dkk115.coy.model.Asks
import dev.dkk115.coy.model.Blocked
import dev.dkk115.coy.model.Cache
import dev.dkk115.coy.model.ChangedLine
import dev.dkk115.coy.model.ChangedPart
import dev.dkk115.coy.model.ComputerUpdate.Stand
import dev.dkk115.coy.model.Content
import dev.dkk115.coy.model.Decision
import dev.dkk115.coy.model.End
import dev.dkk115.coy.model.FileRef
import dev.dkk115.coy.model.FoundTask
import dev.dkk115.coy.model.From
import dev.dkk115.coy.model.Given
import dev.dkk115.coy.model.Handing
import dev.dkk115.coy.model.Hitch
import dev.dkk115.coy.model.Link
import dev.dkk115.coy.model.ModelGroup
import dev.dkk115.coy.model.ModelName
import dev.dkk115.coy.model.Named
import dev.dkk115.coy.model.Option
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.model.Parcel
import dev.dkk115.coy.model.PendingUndo
import dev.dkk115.coy.model.Progress
import dev.dkk115.coy.model.Prompt
import dev.dkk115.coy.model.RequestRef
import dev.dkk115.coy.model.Row
import dev.dkk115.coy.model.Session
import dev.dkk115.coy.model.SessionRef
import dev.dkk115.coy.model.Shelf
import dev.dkk115.coy.model.SideChat
import dev.dkk115.coy.model.Stage
import dev.dkk115.coy.model.Step
import dev.dkk115.coy.model.Tone
import dev.dkk115.coy.model.Trouble
import dev.dkk115.coy.model.Waiting
import dev.dkk115.coy.model.WaitsFor
import dev.dkk115.coy.model.Work
import dev.dkk115.coy.core.Asks as CommandAsks
import dev.dkk115.coy.model.Agent as ModelAgent
import dev.dkk115.coy.model.Back as ModelBack
import dev.dkk115.coy.model.Became as ModelBecame
import dev.dkk115.coy.model.Branch as ModelBranch
import dev.dkk115.coy.model.Change as ModelChange
import dev.dkk115.coy.model.ChangedFile as ModelChangedFile
import dev.dkk115.coy.model.ChangesOf as ModelChangesOf
import dev.dkk115.coy.model.ComputerUpdate as ModelComputerUpdate
import dev.dkk115.coy.model.ContextSize as ModelContextSize
import dev.dkk115.coy.model.ContextUse as ModelContextUse
import dev.dkk115.coy.model.Damage as ModelDamage
import dev.dkk115.coy.model.Doing as ModelDoing
import dev.dkk115.coy.model.Ending as ModelEnding
import dev.dkk115.coy.model.Failure as ModelFailure
import dev.dkk115.coy.model.FolderAnswer as ModelFolderAnswer
import dev.dkk115.coy.model.Goal as ModelGoal
import dev.dkk115.coy.model.GoalAct as ModelGoalAct
import dev.dkk115.coy.model.GoalState as ModelGoalState
import dev.dkk115.coy.model.GoingBack as ModelGoingBack
import dev.dkk115.coy.model.Here as ModelHere
import dev.dkk115.coy.model.HookCard as ModelHookCard
import dev.dkk115.coy.model.HookFailure as ModelHookFailure
import dev.dkk115.coy.model.HookFolder as ModelHookFolder
import dev.dkk115.coy.model.HookGroup as ModelHookGroup
import dev.dkk115.coy.model.HookMoment as ModelHookMoment
import dev.dkk115.coy.model.HookOwner as ModelHookOwner
import dev.dkk115.coy.model.HookPage as ModelHookPage
import dev.dkk115.coy.model.HookProblem as ModelHookProblem
import dev.dkk115.coy.model.HookQuiet as ModelHookQuiet
import dev.dkk115.coy.model.HookRow as ModelHookRow
import dev.dkk115.coy.model.HookRule as ModelHookRule
import dev.dkk115.coy.model.HookRuns as ModelHookRuns
import dev.dkk115.coy.model.HookSwitch as ModelHookSwitch
import dev.dkk115.coy.model.HookTarget as ModelHookTarget
import dev.dkk115.coy.model.HookView as ModelHookView
import dev.dkk115.coy.model.HowFar as ModelHowFar
import dev.dkk115.coy.model.Lasting as ModelLasting
import dev.dkk115.coy.model.LineKind as ModelLineKind
import dev.dkk115.coy.model.ModelChoice as ModelModelChoice
import dev.dkk115.coy.model.NoWay as ModelNoWay
import dev.dkk115.coy.model.Older as ModelOlder
import dev.dkk115.coy.model.Passage as ModelPassage
import dev.dkk115.coy.model.Plan as ModelPlan
import dev.dkk115.coy.model.PlanAmount as ModelPlanAmount
import dev.dkk115.coy.model.PlanLimit as ModelPlanLimit
import dev.dkk115.coy.model.ProjectChanges as ModelProjectChanges
import dev.dkk115.coy.model.Question as ModelQuestion
import dev.dkk115.coy.model.Request as ModelRequest
import dev.dkk115.coy.model.Returned as ModelReturned
import dev.dkk115.coy.model.ReturnedFile as ModelReturnedFile
import dev.dkk115.coy.model.Run as ModelRun
import dev.dkk115.coy.model.Sender as ModelSender
import dev.dkk115.coy.model.SentFile as ModelSentFile
import dev.dkk115.coy.model.SideAnswerer as ModelSideAnswerer
import dev.dkk115.coy.model.SideExchange as ModelSideExchange
import dev.dkk115.coy.model.SideState as ModelSideState
import dev.dkk115.coy.model.SideTrouble as ModelSideTrouble
import dev.dkk115.coy.model.SideWhy as ModelSideWhy
import dev.dkk115.coy.model.StartContext as ModelStartContext
import dev.dkk115.coy.model.StartItem as ModelStartItem
import dev.dkk115.coy.model.StartPart as ModelStartPart
import dev.dkk115.coy.model.StepGroup as ModelStepGroup
import dev.dkk115.coy.model.Told as ModelTold
import dev.dkk115.coy.model.ToolState as ModelToolState
import dev.dkk115.coy.model.TurnChanges as ModelTurnChanges
import dev.dkk115.coy.model.UndoTold as ModelUndoTold
import dev.dkk115.coy.model.UsedUp as ModelUsedUp
import dev.dkk115.coy.model.WayBack as ModelWayBack
import dev.dkk115.coy.model.WayOn as ModelWayOn
import dev.dkk115.coy.model.WaysOn as ModelWaysOn
import dev.dkk115.coy.model.WentBack as ModelWentBack

// The types of the Rust library in those of the app. Nothing outside this package knows the former, so that a screen can be shown
// with a state that somebody made up.

internal fun ModelHookTarget.toCore(): HookTarget = when (this) {
    is ModelHookTarget.Page -> HookTarget.Page(project)
    is ModelHookTarget.Card -> HookTarget.Card(here.toCore())
}

internal fun PageRefusal.toModel(): PageTrouble = when (this) {
    is PageRefusal.Nobody -> PageTrouble.Nobody
    is PageRefusal.Own -> PageTrouble.Own
    is PageRefusal.TooOld -> PageTrouble.OldComputer
    is PageRefusal.Unreachable -> PageTrouble.Away
    is PageRefusal.Failed -> PageTrouble.Failed
}

internal fun HookFailure.toModel(): ModelHookFailure = when (this) {
    HookFailure.OldComputer -> ModelHookFailure.OldComputer
    HookFailure.Busy -> ModelHookFailure.Busy
    is HookFailure.Refused -> ModelHookFailure.Refused(reason)
    HookFailure.Away -> ModelHookFailure.Away
    HookFailure.Unknown -> ModelHookFailure.Unknown
    HookFailure.Failed -> ModelHookFailure.Failed
}

internal fun HookView.toModel(): ModelHookView = when (this) {
    is HookView.Failed -> ModelHookView.Failed(why.toModel())
    is HookView.Card -> ModelHookView.Card(card?.let { ModelHookCard(it.path, it.rows.map { row -> row.toModel() }, it.isChanging, it.refused) })
    is HookView.Page -> ModelHookView.Page(page.toModel())
}

private fun HookPage.toModel() = ModelHookPage(
    all.toModel(),
    groups.map { group -> ModelHookGroup(group.owner.toModel(), group.rows.map { it.toModel() }) },
    folder?.let { ModelHookFolder(it.path, it.answer.toModel(), it.isChanging, it.refused) },
    problems.map { ModelHookProblem(it.file, it.text) },
)

private fun HookSwitch.toModel() = ModelHookSwitch(on, isChanging, refused)

private fun HookOwner.toModel(): ModelHookOwner = when (this) {
    HookOwner.Own -> ModelHookOwner.Own
    HookOwner.Env -> ModelHookOwner.Env
    is HookOwner.Plugin -> ModelHookOwner.Plugin(id, title)
    is HookOwner.Project -> ModelHookOwner.Project(path)
}

private fun HookRow.toModel() = ModelHookRow(
    name,
    moment.toModel(),
    event,
    matcher,
    runs.toModel(),
    switch.toModel(),
    quiet?.toModel(),
    agents,
    byModel,
    isNew,
)

private fun HookRuns.toModel(): ModelHookRuns = when (this) {
    is HookRuns.Program -> ModelHookRuns.Program(line, name)
    is HookRuns.Address -> ModelHookRuns.Address(line)
    is HookRuns.Tool -> ModelHookRuns.Tool(line)
    is HookRuns.Question -> ModelHookRuns.Question(line)
    is HookRuns.Rule -> ModelHookRuns.Rule(action.toModel())
}

internal fun ModelFolderAnswer.toCore(): FolderAnswer = when (this) {
    ModelFolderAnswer.None -> FolderAnswer.NONE
    ModelFolderAnswer.Yes -> FolderAnswer.YES
    ModelFolderAnswer.No -> FolderAnswer.NO
}

private fun FolderAnswer.toModel(): ModelFolderAnswer = when (this) {
    FolderAnswer.NONE -> ModelFolderAnswer.None
    FolderAnswer.YES -> ModelFolderAnswer.Yes
    FolderAnswer.NO -> ModelFolderAnswer.No
}

private fun HookRule.toModel(): ModelHookRule = when (this) {
    HookRule.ALLOW -> ModelHookRule.Allow
    HookRule.ASK -> ModelHookRule.Ask
    HookRule.REFUSE -> ModelHookRule.Refuse
    HookRule.CHANGE -> ModelHookRule.Change
}

private fun HookQuiet.toModel(): ModelHookQuiet = when (this) {
    HookQuiet.ALL_OFF -> ModelHookQuiet.AllOff
    HookQuiet.UNANSWERED -> ModelHookQuiet.Unanswered
    HookQuiet.REFUSED -> ModelHookQuiet.Refused
    HookQuiet.PLUGIN_OFF -> ModelHookQuiet.PluginOff
    HookQuiet.OTHER_SYSTEM -> ModelHookQuiet.OtherSystem
    HookQuiet.OFF_IN_FILE -> ModelHookQuiet.OffInFile
    HookQuiet.UNKNOWN_MOMENT -> ModelHookQuiet.UnknownMoment
    HookQuiet.NOBODY -> ModelHookQuiet.Nobody
}

private fun HookMoment.toModel(): ModelHookMoment = when (this) {
    HookMoment.BEFORE_TOOL -> ModelHookMoment.BeforeTool
    HookMoment.AFTER_TOOL -> ModelHookMoment.AfterTool
    HookMoment.TOOL_FAILED -> ModelHookMoment.ToolFailed
    HookMoment.AFTER_TOOLS -> ModelHookMoment.AfterTools
    HookMoment.MESSAGE_SENT -> ModelHookMoment.MessageSent
    HookMoment.TURN_ENDS -> ModelHookMoment.TurnEnds
    HookMoment.TURN_FAILS -> ModelHookMoment.TurnFails
    HookMoment.AGENT_STARTS -> ModelHookMoment.AgentStarts
    HookMoment.AGENT_ENDS -> ModelHookMoment.AgentEnds
    HookMoment.CONVERSATION_OPENS -> ModelHookMoment.ConversationOpens
    HookMoment.CONVERSATION_CLOSES -> ModelHookMoment.ConversationCloses
    HookMoment.BEFORE_COMPACTION -> ModelHookMoment.BeforeCompaction
    HookMoment.AFTER_COMPACTION -> ModelHookMoment.AfterCompaction
    HookMoment.FOLDER_CHANGES -> ModelHookMoment.FolderChanges
    HookMoment.UNKNOWN -> ModelHookMoment.Unknown
}

internal fun SideTrouble.toModel() = ModelSideTrouble(
    when (why) {
        SideWhy.NO_CONVERSATION -> ModelSideWhy.NoConversation
        SideWhy.NO_MODEL -> ModelSideWhy.NoModel
        SideWhy.BUSY -> ModelSideWhy.Busy
        SideWhy.TOO_LONG -> ModelSideWhy.TooLong
        SideWhy.OTHER_VERSION -> ModelSideWhy.OtherVersion
        SideWhy.UNREACHABLE -> ModelSideWhy.Unreachable
        SideWhy.CUT_OFF -> ModelSideWhy.CutOff
        SideWhy.NO_WORDS -> ModelSideWhy.NoWords
        SideWhy.OTHER -> ModelSideWhy.Other
    },
    detail,
)

private fun SideExchange.toModel() = ModelSideExchange(
    id,
    question,
    askedAt,
    answer,
    when (state) {
        SideState.RUNNING -> ModelSideState.Running
        SideState.DONE -> ModelSideState.Done
        SideState.STOPPED -> ModelSideState.Stopped
        SideState.FAILED -> ModelSideState.Failed
    },
    trouble?.toModel(),
    model,
    linked,
)

private fun SideAnswerer.toModel() = ModelSideAnswerer(choice.toModel(), name)

internal fun PhoneUpdate.SideChat.applyTo(before: SideChat): SideChat {
    val next = if (reset) ArrayList() else ArrayList(before.exchanges)
    for (edit in edits) {
        when (edit) {
            is SideEdit.Splice -> next.splice(edit.at.place(), edit.remove.place(), edit.insert.map { it.toModel() })
            is SideEdit.Replace -> next.replace(edit.at.place(), edit.item.toModel()) { it.id }
        }
    }
    return SideChat(
        exchanges = next.onlyOnce { it.id },
        sending = info.sending,
        isRead = info.isRead,
        supported = info.supported,
        trouble = info.trouble?.toModel(),
        answers = info.answers?.toModel(),
        chosen = info.chosen?.toModel(),
        tokens = info.tokens,
        cached = info.cached,
        refused = before.refused,
    )
}

internal fun TurnChanges.toModel() = ModelTurnChanges(checkpoint, files.map { it.toModel() }, canUndo, canReapply)

internal fun ProjectChanges.toModel() = ModelProjectChanges(branch, files.map { it.toModel() }, leftOut.count())

private fun ChangedFile.toModel() = ModelChangedFile(
    path,
    before,
    when (became) {
        Became.ADDED -> ModelBecame.Added
        Became.CHANGED -> ModelBecame.Changed
        Became.DELETED -> ModelBecame.Deleted
        Became.RENAMED -> ModelBecame.Renamed
    },
    added.count(),
    removed.count(),
    binary,
    undone,
)

private fun ULong.count() = coerceAtMost(Int.MAX_VALUE.toULong()).toInt()

internal fun ModelChangesOf.toCore(): ChangesOf = when (this) {
    is ModelChangesOf.ATurn -> ChangesOf.Turn(ref.session, checkpoint)
    is ModelChangesOf.AProject -> ChangesOf.Project(ref.session)
}

internal fun UndoTold.toModel() =
    ModelUndoTold(done, says?.toModel(), why?.toModel(), files.mapIndexed { at, file -> file to reasons.getOrNull(at)?.toModel() }, note?.toModel())

internal fun ModelHere.toCore(): Here = when (this) {
    is ModelHere.InSession -> Here.Session(id)
    is ModelHere.NewTask -> Here.Folder(folder)
}

internal fun LinkState.toModel(): Link = when (this) {
    is LinkState.Connecting -> if (problem.isKeyGone()) Link.Ended(End.KeyGone) else Link.Connecting(attempt.place(), problem?.toModel())
    is LinkState.Online -> Link.Online(core.version, core.connectedFrom.toModel())
    is LinkState.Reconnecting -> if (problem.isKeyGone()) Link.Ended(End.KeyGone) else Link.Reconnecting(attempt.place(), problem?.toModel())
    is LinkState.Closed -> Link.Ended(why.toModel())
}

private fun ConnectedFrom.toModel(): From = when (this) {
    ConnectedFrom.HOME -> From.Home
    ConnectedFrom.OUTSIDE -> From.Outside
    ConnectedFrom.VPN -> From.Vpn
    ConnectedFrom.CABLE -> From.Cable
    ConnectedFrom.HOTSPOT -> From.Hotspot
}

/** No try that follows can go better. */
private fun LinkProblem?.isKeyGone() = this is LinkProblem.Signer && PhoneKey.isGone(why)

/** Why a connection could not even be made. */
internal fun Exception.toEnd(): End = when {
    this !is ReachFailure.Key -> End.Failed
    PhoneKey.isGone(why) -> End.KeyGone
    else -> End.KeyBusy
}

private fun LinkProblem.toModel(): Trouble = when (this) {
    LinkProblem.NoNetwork -> Trouble.NoNetwork
    LinkProblem.Unreachable -> Trouble.Unreachable
    is LinkProblem.Signer -> Trouble.Key
    is LinkProblem.Other -> Trouble.Other
}

private fun Closing.toModel(): End = when (this) {
    Closing.Removed -> End.Removed
    is Closing.Contract -> if (ours < oldest) End.AppTooOld else End.ComputerTooOld(coreVersion)
    is Closing.OtherVersion -> End.OtherVersion(core, app)
    Closing.ByApp -> End.Closed
    is Closing.Failed -> End.Failed
}

internal fun SessionItem.toModel(computer: String): Session {
    val named = title.isNotBlank()
    return Session(
        ref = SessionRef(computer, id),
        title = if (named) title.trim() else preview.trim(),
        begins = if (named && preview.trim() != title.trim()) preview.trim() else "",
        folder = folder,
        activeAt = activeAt,
        working = working,
        waitsFor =
            when {
                hasQuestion -> WaitsFor.Answer
                needsApproval -> WaitsFor.Approval
                else -> null
            },
        far = howFar?.toModel(),
        goesOnAt = goesOnAt,
    )
}

private fun HowFar.toModel() = ModelHowFar(done.place(), of.place(), inHand)

private fun Steps.toModel(): Progress = Progress(
    far = howFar.toModel(),
    pace =
        when (pace) {
            StepsPace.GOES_ON -> Progress.Pace.GoesOn
            StepsPace.RESTS -> Progress.Pace.Rests
            StepsPace.STOPPED -> Progress.Pace.Stopped
            StepsPace.FINISHED -> Progress.Pace.Finished
        },
    left =
        left.map { group ->
            val heading =
                when (val heading = group.heading) {
                    StepHeading.None -> ModelStepGroup.Heading.None
                    is StepHeading.Phase -> ModelStepGroup.Heading.Phase(heading.name)
                    StepHeading.Others -> ModelStepGroup.Heading.Others
                }
            ModelStepGroup(heading, group.steps.map { it.toModel() })
        },
    dropped = dropped.map { it.toModel() },
    done = done.map { it.toModel() },
    agents = agents.map { AgentProgress(it.name, it.howFar?.toModel(), it.waits) },
)

private fun StepItem.toModel(): Step = Step(
    id = id,
    words = words,
    note = note,
    state =
        when (state) {
            StepState.OPEN -> Step.State.Open
            StepState.IN_HAND -> Step.State.InHand
            StepState.DONE -> Step.State.Done
            StepState.DROPPED -> Step.State.Dropped
        },
)

internal fun Request.toModel(computer: String): ModelRequest = ModelRequest(
    ref = RequestRef(computer, id),
    session = SessionRef(computer, session),
    asks =
        when (val kind = kind) {
            is RequestKind.Tool -> {
                Asks.Leave(kind.tool, kind.target?.ifBlank { null }, kind.lasting?.toModel(), kind.change?.toModel(), kind.phone?.ifBlank { null })
            }

            is RequestKind.Questions -> {
                Asks.Questions(kind.questions.map { it.toModel() })
            }

            is RequestKind.Command -> {
                Asks.Command(
                    kind.command,
                    kind.said,
                    kind.sure,
                    kind.question,
                    kind.before,
                    kind.kind.toModel(),
                    kind.yes,
                    kind.no,
                    kind.takesAnswer,
                    kind.canRunAgain,
                )
            }

            is RequestKind.AtTheCore -> {
                when (val what = kind.what) {
                    CoreOnly.Secret -> Asks.AtTheComputer(Handing.Secret)
                    CoreOnly.Takeover -> Asks.AtTheComputer(Handing.Takeover)
                    is CoreOnly.Other -> Asks.AtTheComputer(Handing.Other, what.word)
                }
            }
        },
    reason = reason?.trim()?.ifEmpty { null },
    folder = folder,
    askedAt = askedAt,
    until = expiresAt,
)

private fun CommandAsks.toModel(): Prompt = when (this) {
    CommandAsks.YES_NO -> Prompt.YesNo
    CommandAsks.TEXT -> Prompt.Text
    CommandAsks.PASSWORD -> Prompt.Password
    CommandAsks.CODE -> Prompt.Code
    CommandAsks.KEY -> Prompt.Key
}

internal fun Change.toModel(): ModelChange = ModelChange(
    path = path,
    parts = hunks.filter { it.lines.isNotEmpty() }.map { hunk -> ChangedPart(hunk.path, !hunk.relative, hunk.lines.map { it.toModel() }) },
    cut = cut,
)

private fun ChangeLine.toModel(): ChangedLine = when (kind) {
    LineKind.ADDED -> ChangedLine(ModelLineKind.Added, new?.toInt(), text)
    LineKind.REMOVED -> ChangedLine(ModelLineKind.Removed, old?.toInt(), text)
    LineKind.CONTEXT -> ChangedLine(ModelLineKind.Same, new?.toInt(), text)
}

private fun Lasting.toModel(): ModelLasting = when (this) {
    Lasting.SESSION -> ModelLasting.Session
    Lasting.AGENT -> ModelLasting.Agent
    Lasting.ALWAYS -> ModelLasting.Always
}

private fun Question.toModel(): ModelQuestion = ModelQuestion(
    text = question,
    header = header?.ifBlank { null },
    options = options.map { Option(it.label, it.description?.ifBlank { null }) },
    several = several,
    recommended = recommended?.place(),
)

internal fun Decision.toCore(): Answer = when (this) {
    Decision.Allow -> Answer.Allow
    Decision.AllowLasting -> Answer.AllowAlways
    is Decision.AllowBy -> Answer.AllowBy(rules)
    is Decision.Deny -> Answer.Deny(reason?.trim()?.ifEmpty { null })
    is Decision.Answers -> if (answers.all { it == null }) Answer.Dismiss else Answer.Answers(answers.map { it?.toCore() })
    Decision.Dismiss -> Answer.Dismiss
    is Decision.Typed -> if (secret) Answer.TypeSecret(text) else Answer.Type(text)
    Decision.Stop -> Answer.Stop
    Decision.RunAgain -> Answer.RunAgain
}

private fun Given.toCore() = QuestionAnswer(picked, words)

internal fun ConversationState.toModel(): About = About(
    title = title.trim(),
    working = working,
    doing = doing?.toModel()?.takeIf { working },
    waiting = waiting.map { Waiting(it.name, it.text) },
    model = provider?.let { from -> model?.let { ModelModelChoice(from, it, effort) } },
    use = context?.toModel(),
    cache = cache?.toModel(),
    plan = plan?.toModel(),
    progress = steps?.toModel(),
    ways = waysOn?.toModel(),
    goesOnAt = goesOnAt,
    ultracode = ultracode,
    runs = runs.filter { it.state == RunState.RUNNING }.map { it.toModel() },
    goal = goal?.toModel(),
    undo = undo?.toModel(),
    damage = damage?.let { ModelDamage(it.repairable, it.keptUntil) },
    older =
        when (older) {
            Older.NOTHING -> ModelOlder.Nothing
            Older.MORE -> ModelOlder.More
            Older.READING -> ModelOlder.Reading
            Older.FAILED -> ModelOlder.Failed
        },
)

private fun Goal.toModel() = ModelGoal(words, state.toModel(), turns.place(), limitMs, usedMs, runsSince)

private fun GoalState.toModel(): ModelGoalState = when (this) {
    GoalState.Active -> ModelGoalState.Active
    GoalState.Paused -> ModelGoalState.Paused
    GoalState.Asks -> ModelGoalState.Asks
    is GoalState.Blocked -> ModelGoalState.Blocked(why)
    GoalState.OutOfUsage -> ModelGoalState.OutOfUsage
    GoalState.OutOfTime -> ModelGoalState.OutOfTime
    GoalState.Reached -> ModelGoalState.Reached
}

internal fun ModelGoalAct.toCore(): GoalAct = when (this) {
    ModelGoalAct.Pause -> GoalAct.PAUSE
    ModelGoalAct.Resume -> GoalAct.RESUME
    ModelGoalAct.End -> GoalAct.END
    ModelGoalAct.PutAway -> GoalAct.PUT_AWAY
}

private fun Undo.toModel() = PendingUndo(operation, waits = unfinished && !goesOn, told = kept?.toModel())

private fun Left.toModel(): ModelTold = when (this) {
    is Left.Over -> told.toModel()
    is Left.Stuck -> told.toModel()
}

private fun Told.toModel() = ModelTold(line.toModel(), why?.toModel(), about.map { it.toModel() })

private fun dev.dkk115.coy.core.About.toModel() = Named(name.toModel(), tag?.toModel())

internal fun GoingBack.toModel(): ModelGoingBack = when (this) {
    is GoingBack.Refused -> {
        ModelGoingBack.Refused(told.toModel())
    }

    is GoingBack.Ask -> {
        with(asked) {
            ModelGoingBack.Ask(
                files.map { it.toModel() },
                ends.map { it.toModel() },
                notes.map { it.toModel() },
                ways.map { ModelWayBack(it.label.toModel(), it.back.toModel()) },
            )
        }
    }
}

private fun Back.toModel(): ModelBack = when (this) {
    is Back.Undo -> ModelBack.Undo(position, token, files)
    is Back.ConversationOnly -> ModelBack.ConversationOnly(position)
}

internal fun ModelBack.toCore(): Back = when (this) {
    is ModelBack.Undo -> Back.Undo(position, token, files)
    is ModelBack.ConversationOnly -> Back.ConversationOnly(position)
}

private fun Returned.toModel() = ModelReturned(text, attachments.map { ModelReturnedFile(it.name, it.mime, it.bytes) })

internal fun WentBack.toModel() = ModelWentBack(prompt?.toModel(), left?.toModel(), changed?.toModel())

internal fun Branch.toModel(computer: String): ModelBranch = when (this) {
    is Branch.Opened -> ModelBranch.Opened(SessionRef(computer, session.id), prompt?.toModel())
    is Branch.Refused -> ModelBranch.Refused(told.toModel())
}

internal fun Found.toModel(computer: String) = Shelf(sessions.map { it.toModel(computer) }, next)

internal fun FoundSession.toModel(computer: String): FoundTask {
    val name = title.ifEmpty { begins }
    return FoundTask(
        SessionRef(computer, id),
        name,
        begins
            .takeIf {
                it != name
            }.orEmpty(),
        folder,
        activeAt,
        archived,
        passage?.let { ModelPassage(it.text, it.byPerson) },
    )
}

private fun Run.toModel() = ModelRun(id, name, done.place(), all.place(), failed.place(), since)

private fun WaysOn.toModel(): ModelWaysOn = ModelWaysOn(
    row = row,
    turn = turn,
    ways =
        ways.map {
            when (it) {
                WayOn.OtherModel -> ModelWayOn.OtherModel
                is WayOn.WhenReset -> ModelWayOn.WhenReset(it.at)
                WayOn.Now -> ModelWayOn.Now
                WayOn.Again -> ModelWayOn.Again
            }
        },
)

internal fun NoWay.toModel(): ModelNoWay = when (this) {
    NoWay.NOTHING_WENT -> ModelNoWay.NothingWent
    NoWay.NOT_PLANNED -> ModelNoWay.NotPlanned
    NoWay.MODEL -> ModelNoWay.Model
}

internal fun Provider.toModel(): ModelGroup = ModelGroup(id, name, models.map { ModelName(it.id, it.name, mark = it.mark) })

internal fun Provider.withEfforts(): ModelGroup = ModelGroup(id, name, models.map { ModelName(it.id, it.name, it.efforts, it.mark) })

private fun CacheView.toModel() = Cache(
    endsAt = endsAt,
    about = about,
    gone =
        when (gone) {
            CacheGone.EXPIRED -> Cache.Gone.Expired
            CacheGone.REWRITTEN -> Cache.Gone.Rewritten
            CacheGone.PROVIDER -> Cache.Gone.Provider
            CacheGone.MODEL -> Cache.Gone.Model
            CacheGone.ACCOUNT -> Cache.Gone.Account
            null -> null
        },
    open = open,
    keeps =
        when (val keep = keeps) {
            is CacheKeeps.Refresh -> Cache.Keeps.Refresh(keep.at)
            is CacheKeeps.Summary -> Cache.Keeps.Compact(keep.at)
            is CacheKeeps.HeadEdits -> Cache.Keeps.Tidy(keep.at)
            CacheKeeps.Ready -> Cache.Keeps.Ready
            is CacheKeeps.Held -> Cache.Keeps.Held(keep.resumes.toModel())
            is CacheKeeps.Stopped -> Cache.Keeps.Stopped(keep.why.toModel())
            null -> null
        },
    next =
        when (next) {
            CacheNext.HEAD_EDITS -> Cache.Next.HeadEdits
            CacheNext.SUMMARY -> Cache.Next.Summary
            CacheNext.HELD -> Cache.Next.Held
            CacheNext.WHOLE -> Cache.Next.Whole
            null -> null
        },
    again = again,
    refreshed = refreshed.place(),
    act =
        when (act) {
            CacheAct.STOP -> Cache.Act.Stop
            CacheAct.RESUME -> Cache.Act.Resume
            null -> null
        },
    stopped = stopped?.toModel(),
    held = held,
    front = front?.let { Cache.Front(it.tokens, it.expiresAt) },
)

private fun CacheWork.toModel() = when (this) {
    CacheWork.REFRESH -> Cache.Work.Refresh
    CacheWork.COMPACT -> Cache.Work.Compact
    CacheWork.TIDY -> Cache.Work.Tidy
}

internal fun ComputerUpdate.toModel() = ModelComputerUpdate(
    running = running,
    stand =
        when (stand) {
            UpdateStand.NEWEST -> Stand.Newest
            UpdateStand.UNCHECKED -> Stand.Unchecked
            UpdateStand.OFF -> Stand.Off
            UpdateStand.LOOKING -> Stand.Looking
            UpdateStand.OFFERED -> Stand.Offered
            UpdateStand.DOWNLOADING -> Stand.Downloading
            UpdateStand.INSTALLING -> Stand.Installing
            UpdateStand.READY -> Stand.Ready
            UpdateStand.NEEDS_RIGHTS -> Stand.NeedsRights
            UpdateStand.BY_HAND -> Stand.ByHand
            UpdateStand.UNPROVEN -> Stand.Unproven
            UpdateStand.NO_RELEASE -> Stand.NoRelease
            UpdateStand.UNKNOWN -> Stand.Unknown
        },
    version = version,
    percent = percent?.toInt(),
    restarts = restarts,
    waitsFor =
        when (waitsFor) {
            UpdateWaitsFor.CORE -> ModelComputerUpdate.WaitsFor.Core
            UpdateWaitsFor.TASKS -> ModelComputerUpdate.WaitsFor.Tasks
            UpdateWaitsFor.ANSWER -> ModelComputerUpdate.WaitsFor.Answer
            UpdateWaitsFor.COMMANDS -> ModelComputerUpdate.WaitsFor.Commands
            UpdateWaitsFor.KEYS -> ModelComputerUpdate.WaitsFor.Keys
            UpdateWaitsFor.FILES -> ModelComputerUpdate.WaitsFor.Files
            null -> null
        },
    tasks = tasks.place(),
    commands = commands.place(),
    checkedAt = checkedAt,
    trouble =
        when (trouble) {
            UpdateTrouble.OFFLINE -> ModelComputerUpdate.Trouble.Offline
            UpdateTrouble.NO_ROOM -> ModelComputerUpdate.Trouble.NoRoom
            UpdateTrouble.REFUSED -> ModelComputerUpdate.Trouble.Refused
            null -> null
        },
    acts =
        acts.mapTo(LinkedHashSet()) {
            when (it) {
                UpdateAct.CHECK -> ModelComputerUpdate.Act.Check
                UpdateAct.UPDATE -> ModelComputerUpdate.Act.Update
                UpdateAct.RESTART -> ModelComputerUpdate.Act.Restart
                UpdateAct.RESTART_NOW -> ModelComputerUpdate.Act.RestartNow
                UpdateAct.STOP -> ModelComputerUpdate.Act.Stop
            }
        },
)

internal fun ModelComputerUpdate.Act.toCore(): UpdateAct = when (this) {
    ModelComputerUpdate.Act.Check -> UpdateAct.CHECK
    ModelComputerUpdate.Act.Update -> UpdateAct.UPDATE
    ModelComputerUpdate.Act.Restart -> UpdateAct.RESTART
    ModelComputerUpdate.Act.RestartNow -> UpdateAct.RESTART_NOW
    ModelComputerUpdate.Act.Stop -> UpdateAct.STOP
}

private fun CacheStopped.toModel() = when (this) {
    CacheStopped.OFF -> Cache.Stop.Off
    CacheStopped.PROVIDER -> Cache.Stop.Provider
    CacheStopped.MOST -> Cache.Stop.Most
    CacheStopped.QUOTA -> Cache.Stop.Quota
    CacheStopped.LATE -> Cache.Stop.Late
    CacheStopped.MISSED -> Cache.Stop.Missed
    CacheStopped.FAILED -> Cache.Stop.Failed
}

private fun ContextUse.toModel(): ModelContextUse = ModelContextUse(
    used = used,
    window = window,
    percent = percent.place(),
    nearlyFull = nearlyFull,
    sizes = sizes.map { ModelContextSize(it.tokens, it.said, it.byDefault, it.chosen, it.tight) },
    next = next,
    byPlan = byPlan,
    compacts = compacts,
    estimated = estimated,
)

internal fun StartContext.toModel(): ModelStartContext = ModelStartContext(
    tokens = tokens,
    window = window,
    percent = percent?.place(),
    aLot = isALot,
    parts = parts.map { part -> ModelStartPart(part.kind.toModel(), part.tokens, part.items.map { ModelStartItem(it.name, it.tokens) }, part.page) },
    waiting = waiting,
)

private fun StartKind.toModel(): ModelStartPart.Kind = when (this) {
    StartKind.BASE -> ModelStartPart.Kind.Base
    StartKind.MODEL -> ModelStartPart.Kind.Model
    StartKind.FILES -> ModelStartPart.Kind.Files
    StartKind.PROJECT -> ModelStartPart.Kind.Project
    StartKind.AGENTS -> ModelStartPart.Kind.Agents
    StartKind.SKILLS -> ModelStartPart.Kind.Skills
    StartKind.MEMORY -> ModelStartPart.Kind.Memory
    StartKind.TOOLS -> ModelStartPart.Kind.Tools
    StartKind.MCP -> ModelStartPart.Kind.Mcp
}

private fun Plan.toModel(): ModelPlan = ModelPlan(
    limits = limits.map { ModelPlanLimit(it.span, it.label, it.models, it.left.place(), it.nearlyUsedUp, it.resetsAt) },
    amounts =
        amounts.map {
            val kind =
                when (it.kind) {
                    AmountKind.BALANCE -> ModelPlanAmount.Kind.Balance
                    AmountKind.REMAINING -> ModelPlanAmount.Kind.Remaining
                    AmountKind.CREDITS -> ModelPlanAmount.Kind.Credits
                }
            ModelPlanAmount(kind, it.left)
        },
    at = updatedAt,
)

/** The core's words for what a turn does, as the desktop reads them (`Running::phrase` in composer.rs). */
private fun Doing.toModel(): ModelDoing {
    val work =
        when {
            what == "reconnecting" && retry != null -> {
                when (retry) {
                    "rate_limited" -> Work.RateLimited
                    "overloaded" -> Work.Overloaded
                    "server_error" -> Work.ServerError
                    "auth" -> Work.SignInRefused
                    "policy" -> Work.SafetyRefused
                    "first_response_timeout" -> Work.NoAnswerYet
                    "stalled" -> Work.Stalled
                    else -> Work.Reconnecting
                }
            }

            what == "local-model" -> {
                when (waitsFor) {
                    "measurement" -> Work.LocalSpeed
                    "request" -> Work.LocalAnswer
                    "load" -> Work.LocalLoad
                    else -> Work.LocalReady
                }
            }

            what == "compacting" || what == "auto-clear" -> {
                Work.Compacting
            }

            quiet -> {
                Work.StillThinking
            }

            what == "tool-use" || what == "responding" -> {
                Work.Working
            }

            else -> {
                Work.Thinking
            }
        }
    return ModelDoing(work, since, waitingSince)
}

internal fun RowItem.toModel(computer: String): Row = Row(id, at, content.toModel(computer))

private fun Sender.toModel(computer: String): ModelSender = when (this) {
    is Sender.Automation -> ModelSender.Automation
    is Sender.Session -> ModelSender.Session(SessionRef(computer, id), title)
}

private fun RowContent.toModel(computer: String): Content = when (this) {
    is RowContent.Person -> {
        val thumbnails = attached.map { it.thumbnail }.takeIf { refs -> refs.any { it != null } }.orEmpty()
        Content.Person(text, sentAs, attached.map { it.name }, thumbnails, canGoBack, skills, from?.toModel(computer))
    }

    is RowContent.Reply -> {
        Content.Reply(text, canBranch, linked)
    }

    RowContent.NothingNew -> {
        Content.NothingNew
    }

    is RowContent.Thought -> {
        Content.Thought(line?.ifBlank { null }, text, running)
    }

    is RowContent.Tool -> {
        Content.Tool(
            name = name,
            label = label,
            summary = summary,
            prose = summaryIsProse,
            state = state.toModel(),
            outcome = outcome?.ifBlank { null },
            body = body?.ifBlank { null },
            runningSince = runningSince,
            blocked = verdict?.let { Blocked(it.hard, it.rule, it.reason) },
            agent =
                agent?.let { agent ->
                    ModelAgent(agent.name, agent.tag, agent.session?.let { SessionRef(computer, it) })
                },
        )
    }

    is RowContent.Sent -> {
        Content.Sent(here, phone, files.map { ModelSentFile(it.name, it.size, it.transfer, it.kept) })
    }

    is RowContent.TurnEnd -> {
        Content.TurnEnd(
            ending =
                when (ending) {
                    Ending.DONE -> ModelEnding.Done
                    Ending.STOPPED -> ModelEnding.Stopped
                    Ending.FAILED -> ModelEnding.Failed
                },
            workedMs = workedMs.toLong(),
            tools = tools?.toInt(),
            changes = changes?.toModel(),
            failure = failure?.let { ModelFailure(it.summary, it.recovery, it.details, it.limit?.let { limit -> ModelUsedUp(limit.provider, limit.until) }) },
        )
    }

    is RowContent.Compacted -> {
        Content.Compacted(running, failed, before, after)
    }

    RowContent.Cleared -> {
        Content.Cleared
    }

    is RowContent.ModelChanged -> {
        Content.ModelChanged(model)
    }

    RowContent.Forked -> {
        Content.Forked
    }

    is RowContent.Notice -> {
        Content.Notice(
            tone =
                when (tone) {
                    NoticeTone.INFO -> Tone.Info
                    NoticeTone.WARNING -> Tone.Warning
                    NoticeTone.ERROR -> Tone.Error
                },
            text = text,
            code = code,
            names = params,
        )
    }

    is RowContent.Line -> {
        Content.Line(facts)
    }
}

private fun ToolState.toModel(): ModelToolState = when (this) {
    ToolState.RUNNING -> ModelToolState.Running
    ToolState.DONE -> ModelToolState.Done
    ToolState.WARNED -> ModelToolState.Warned
    ToolState.FAILED -> ModelToolState.Failed
    ToolState.UNKNOWN -> ModelToolState.Unknown
}

internal fun FileItem.toModel(computer: String): Parcel = Parcel(
    ref = FileRef(computer, id),
    comes = way == FileWay.TO_PHONE,
    name = name,
    // An empty file is told from one that nobody has looked at by what has become of it.
    size = size.takeIf { it > 0 || state != FileState.UNHEARD },
    agent = agent?.let { SessionRef(computer, it) },
    note = note?.ifBlank { null },
    session = session?.let { SessionRef(computer, it) },
    stage =
        when (state) {
            FileState.UNHEARD -> Stage.Unheard
            FileState.OFFERED -> Stage.Offered
            FileState.WAITING -> Stage.Waiting
            FileState.MOVING -> Stage.Moving
            FileState.PAUSED -> Stage.Paused
            FileState.DONE -> Stage.Done
            FileState.REFUSED -> Stage.Refused
            FileState.CANCELLED -> Stage.Cancelled
            FileState.FAILED -> Stage.Failed
        },
    why =
        when (why) {
            null -> null
            FileProblem.CHANGED -> Hitch.Changed
            FileProblem.NO_SPACE -> Hitch.NoSpace
            FileProblem.UNREADABLE -> Hitch.Unreadable
            FileProblem.UNWRITABLE -> Hitch.Unwritable
            FileProblem.UNKNOWN_OFFER -> Hitch.Unknown
            FileProblem.PHONE_REMOVED -> Hitch.PhoneRemoved
            FileProblem.PROTOCOL -> Hitch.Protocol
            FileProblem.NO_SESSION -> Hitch.NoSession
            FileProblem.NO_DOWNLOADS -> Hitch.NoDownloads
            FileProblem.TOO_OLD -> Hitch.TooOld
            FileProblem.REFUSED -> Hitch.Refused
        },
    held = held,
    place = place,
    at = at,
    changedAt = changedAt,
    told = told,
)
