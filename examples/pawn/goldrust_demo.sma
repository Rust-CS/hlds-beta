#include <amxmodx>

public plugin_init()
{
    register_plugin("GoldRust Pawn demo", "1.0", "GoldRust");
    register_clcmd("say /pawn", "show_pawn_message");
    server_print("[Pawn] GoldRust demo loaded");
}

public client_putinserver(id)
{
    client_print(id, print_chat, "[Pawn] Type /pawn to test the plugin.");
}

public show_pawn_message(id)
{
    new name[32];
    get_user_name(id, name, charsmax(name));
    client_print(id, print_chat, "[Pawn] The AMXX plugin is running, %s.", name);
    return PLUGIN_HANDLED;
}
