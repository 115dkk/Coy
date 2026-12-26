/* A hook for PreToolUse: refuses to write to a .env file. Needs the library cJSON. */
#include <cjson/cJSON.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The whole input, ended with a zero. */
static char *read_input(void) {
    size_t size = 0, room = 1 << 16;
    char *text = malloc(room);
    while (text) {
        size += fread(text + size, 1, room - size - 1, stdin);
        if (feof(stdin) || ferror(stdin)) {
            text[size] = 0;
            return text;
        }
        text = realloc(text, room *= 2);
    }
    return NULL;
}

int main(void) {
    char *input = read_input();
    cJSON *call = input ? cJSON_Parse(input) : NULL;
    if (!call) {
        fputs("the guard cannot read its input\n", stderr);
        return 1;
    }
    const char *path = cJSON_GetStringValue(cJSON_GetObjectItem(cJSON_GetObjectItem(call, "tool_input"), "file_path"));
    size_t length = path ? strlen(path) : 0;
    if (length >= 4 && !strcmp(path + length - 4, ".env") && (length == 4 || strchr("/\\", path[length - 5]))) {
        fputs("Secrets stand in .env. Ask the person to change it.\n", stderr);
        return 2;
    }
    return 0;
}
