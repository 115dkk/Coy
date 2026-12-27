package dev.dkk115.coy.model

/** What a task would begin with before anything is said. Numbers of tokens come as they are written: `11.2k`. */
data class StartContext(
    val tokens: String,
    /** So many can be used, and how much of a hundred it is; null where that is not known. */
    val window: String? = null,
    val percent: Int? = null,
    val aLot: Boolean = false,
    /** In the order in which they are shown. */
    val parts: List<StartPart> = emptyList(),
    /** MCP servers that are still connecting, and so not counted. */
    val waiting: List<String> = emptyList(),
)

data class StartPart(
    val kind: Kind,
    val tokens: String,
    /** The files or the servers, the largest first. */
    val items: List<StartItem> = emptyList(),
    /** The page of the computer's settings where it can be made smaller. */
    val page: String? = null,
) {
    enum class Kind { Base, Model, Files, Project, Agents, Skills, Memory, Tools, Mcp }
}

/** [name]: that of a server, or the path of a file. */
data class StartItem(val name: String, val tokens: String)
