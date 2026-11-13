function initServer()
{
    echo("\n--------- Initializing FPS: Server ---------");
    $Server::Status = "Unknown";
    $Server::TestCheats = 1;
    initBaseServer();
    exec("./scripts/commands.cs");
    exec("./scripts/game.cs");
    exec("./scripts/botz.cs");
}

function initDedicated()
{
    enableWinConsole(1);
    echo("\n--------- Starting Dedicated Server ---------");
    $Server::Dedicated = 1;
    createServer("MultiPlayer", "fps/data/missions/lobby.mis");
}
