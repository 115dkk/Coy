package dev.dkk115.coy.model

// How a conversation goes on that a limit or an error has stopped, as the library tells it. Which ways there are is decided there
// (`ways_on.rs`), for the desktop as well.

/** The ways on at the end of a conversation, never without any. [row]: the one that says why it has stopped. [turn]: what goes on. */
data class WaysOn(val row: String, val turn: String, val ways: List<WayOn>)

sealed interface WayOn {
    /** In a model that the person picks. */
    data object OtherModel : WayOn

    /** By itself, once the limit starts anew. */
    data class WhenReset(val at: Long) : WayOn

    /** At once, in the model that the conversation has. */
    data object Now : WayOn

    /** The same once more, after an error that may have passed. */
    data object Again : WayOn
}

/** Why the computer did not go on. */
enum class NoWay {
    /** The turn is not the last one any more, or something else is on its way. */
    NothingWent,

    /** It cannot go on by itself. */
    NotPlanned,

    /** Not in the model that was picked. */
    Model,
}

/** The models of a provider that a stopped conversation can go on in, or that a setting can have. */
data class ModelGroup(val provider: String, val name: String, val models: List<ModelName>)

/**
 * [efforts]: how much it can be told to think, by the ids of the core. None where it cannot be told, or where nobody chooses it.
 * [mark]: the access program that the account has for it, by its provider's name (`CVP: Defense Access`).
 */
data class ModelName(val id: String, val name: String, val efforts: List<String> = emptyList(), val mark: String? = null)

/** The models of a computer, as far as they have been read. */
sealed interface ModelsRead {
    data object Reading : ModelsRead

    data object Failed : ModelsRead

    data class Known(val all: List<ModelGroup>) : ModelsRead
}

/** The model by its ids; null where the list does not have it, as when its provider is signed out. */
fun List<ModelGroup>.find(choice: ModelChoice): ModelName? = find { it.provider == choice.provider }?.models?.find { it.id == choice.model }

/** A model that was chosen, by the ids of the core. [effort]: null leaves it to the computer. */
data class ModelChoice(val provider: String, val model: String, val effort: String? = null)
