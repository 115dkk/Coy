// A hook for PreToolUse: refuses to write to a .env file. Needs the library nlohmann/json.
#include <iostream>
#include <nlohmann/json.hpp>
#include <string>

int main() {
    auto call = nlohmann::json::parse(std::cin, nullptr, false);
    if (!call.is_object()) {
        std::cerr << "the guard cannot read its input\n";
        return 1;
    }
    std::string path = call.value("/tool_input/file_path"_json_pointer, "");
    if (path.substr(path.find_last_of("/\\") + 1) == ".env") {
        std::cerr << "Secrets stand in .env. Ask the person to change it.\n";
        return 2;
    }
}
