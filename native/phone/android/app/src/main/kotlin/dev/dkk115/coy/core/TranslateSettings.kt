package dev.dkk115.coy.core

import dev.dkk115.coy.model.Confirms as ModelConfirms
import dev.dkk115.coy.model.Entry as ModelEntry
import dev.dkk115.coy.model.ModelChoice as ModelModelChoice
import dev.dkk115.coy.model.Say as ModelSay
import dev.dkk115.coy.model.Setting as ModelSetting
import dev.dkk115.coy.model.SettingChange as ModelSettingChange
import dev.dkk115.coy.model.SettingKind as ModelSettingKind
import dev.dkk115.coy.model.SettingOption as ModelSettingOption
import dev.dkk115.coy.model.SettingsGroup as ModelSettingsGroup
import dev.dkk115.coy.model.SettingsPage as ModelSettingsPage

// The pages of a computer's settings, as Translate.kt does it for the rest.

internal fun SettingsPage.toModel() = ModelSettingsPage(id, title.toModel(), groups.map { it.toModel() }, draft)

internal fun Say.toModel() = ModelSay(text, given, own)

private fun SettingsGroup.toModel() = ModelSettingsGroup(title?.toModel(), items.map { it.toModel() }, under?.toModel())

private fun Setting.toModel() = ModelSetting(id, title.toModel(), kind.toModel(), under?.toModel(), enabled, asks?.toModel())

private fun Confirms.toModel() = ModelConfirms(title.toModel(), what.toModel(), button.toModel(), danger, to)

private fun SettingOption.toModel() = ModelSettingOption(id, title.toModel(), under?.toModel())

private fun SettingKind.toModel(): ModelSettingKind = when (this) {
    is SettingKind.Switch -> ModelSettingKind.Switch(on)
    is SettingKind.OneOf -> ModelSettingKind.OneOf(chosen, options.map { it.toModel() })
    is SettingKind.Number -> ModelSettingKind.Number(value, least, most)
    is SettingKind.Written -> ModelSettingKind.Written(text, lines, hint?.toModel(), usual, code)
    is SettingKind.Time -> ModelSettingKind.Time(at)
    is SettingKind.Listed -> ModelSettingKind.Listed(entries.map { ModelEntry(it.first, it.second) }, first.toModel(), second?.toModel(), code)
    is SettingKind.AModel -> ModelSettingKind.AModel(chosen?.toModel(), none?.toModel())
    is SettingKind.Further -> ModelSettingKind.Further(page, says?.toModel())
    is SettingKind.Shown -> ModelSettingKind.Shown(says.toModel())
    is SettingKind.Press -> ModelSettingKind.Press(danger)
}

internal fun ModelSettingChange.toCore(): SettingChange = when (this) {
    is ModelSettingChange.On -> SettingChange.On(on)
    is ModelSettingChange.Chosen -> SettingChange.Chosen(option)
    is ModelSettingChange.Amount -> SettingChange.Amount(value)
    is ModelSettingChange.Text -> SettingChange.Text(text)
    is ModelSettingChange.Entries -> SettingChange.Entries(entries.map { Entry(it.first, it.second) })
    is ModelSettingChange.Model -> SettingChange.Model(choice?.toCore())
    is ModelSettingChange.Filled -> SettingChange.Filled(fields)
    ModelSettingChange.Pressed -> SettingChange.Pressed
}

internal fun ModelChoice.toModel() = ModelModelChoice(provider, model, effort)

internal fun ModelModelChoice.toCore() = ModelChoice(provider, model, effort)
