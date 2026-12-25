package dev.dkk115.coy.words

import android.content.res.Resources
import dev.dkk115.coy.R
import dev.dkk115.coy.model.Plan
import dev.dkk115.coy.model.PlanAmount
import dev.dkk115.coy.model.PlanLimit

// What is left at a provider, in the words of the desktop's `limits.rs` and `plan_line.rs`.

/** How long a limit runs, and the models that it is for: `7d · Fable`. */
fun Resources.limitName(limit: PlanLimit): String =
    (listOf(limit.span?.let(::elapsed) ?: limit.label).filter { it.isNotEmpty() } + limit.models).joinToString(CoreText.AND)

fun Resources.leftWords(limit: PlanLimit): String = text(R.string.plan_left, "${limit.left}%")

/** When a limit starts anew; null where the provider does not say. */
fun Resources.resetWords(limit: PlanLimit, now: Long): String? = when (val left = limit.resetsIn(now)) {
    null -> null
    0L -> text(R.string.plan_reset_due)
    else -> text(R.string.plan_resets_in, elapsed(left))
}

fun Resources.amountName(amount: PlanAmount): String = text(
    when (amount.kind) {
        PlanAmount.Kind.Balance -> R.string.plan_balance
        PlanAmount.Kind.Remaining -> R.string.plan_remaining
        PlanAmount.Kind.Credits -> R.string.plan_credits
    },
)

fun Resources.amountWords(amount: PlanAmount): String = when {
    amount.left == null -> text(R.string.plan_unlimited)
    amount.kind == PlanAmount.Kind.Credits -> text(R.string.plan_left, amount.left)
    else -> amount.left
}

/** How old an answer is, in whole minutes; null while it is a new one. */
fun Resources.ageWords(plan: Plan, now: Long): String? {
    val at = plan.at?.takeIf { !plan.isRecent(now) } ?: return null
    return text(R.string.plan_updated, elapsed(((now - at) / MINUTE).coerceAtLeast(1) * MINUTE))
}

/** The limits that are nearly used up, for whoever cannot see the mark; null when none is. */
fun Resources.warningWords(plan: Plan?, now: Long): String? {
    val near = plan?.nearlyUsedUp(now).orEmpty().map { "${limitName(it)} (${leftWords(it)})" }
    return if (near.isEmpty()) null else text(R.string.plan_warning, near.joinToString(", "))
}

private const val MINUTE = 60_000L
