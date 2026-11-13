exec("./client/defaults.cs");
exec("./server/defaults.cs");
exec("./client/prefs.cs");
exec("./server/prefs.cs");

package fps
{
    function displayHelp()
    {
        Parent::displayHelp();
        error("Fps Mod options:\n" @ "  -connect <address>     For non-dedicated: Connect to a game at <address>\n" @ "  -lobby                 Start in the lobby\n" @ "  -recordDemo            Record all solo mode games\n" @ "  -playDemo <file>       Playback a specified demo recording\n");
    }

    function parseArgs()
    {
        $recordDemo = 0;
        $playDemo = 0;
        $performanceTest = 0;
        $cheatMode = 0;
        Parent::parseArgs();
        for (%i = 1; %i < $Game::argc; %i++)
        {
            %arg = $Game::argv[%i];
            %nextArg = $Game::argv[%i + 1];
            %hasNextArg = $Game::argc - %i > 1;
            if (%arg $= "-dedicated")
            {
                $Server::Dedicated = 1;
                enableWinConsole(1);
                $argUsed[%i]++;
            }
            else if (%arg $= "-connect")
            {
                $argUsed[%i]++;
                if (%hasNextArg)
                {
                    $JoinGameAddress = %nextArg;
                    $argUsed[%i + 1]++;
                    %i++;
                }
                else
                {
                    error("Error: Missing Command Line argument. Usage: -connect <ip_address>");
                }
            }
            else if (%arg $= "-lobby")
            {
                $startInLobby = 1;
                $argUsed[%i]++;
            }
            else if (%arg $= "-perftest")
            {
                $performanceTest = 1;
                $argUsed[%i]++;
            }
            else if (%arg $= "-recordDemo")
            {
                $recordDemo = 1;
                $argUsed[%i]++;
            }
            else if (%arg $= "-playDemo")
            {
                $argUsed[%i]++;
                if (%hasNextArg)
                {
                    $playDemo = 1;
                    $playDemoFile = %nextArg;
                    $argUsed[%i + 1]++;
                    %i++;
                }
                else
                {
                    error("Error: Missing Command Line argument. Usage: -playDemo <file>");
                }
            }
        }
    }

    function onStart()
    {
        Parent::onStart();
        echo("\n--------- Initializing MOD: FPS ---------");
        exec("./client/init.cs");
        exec("./server/init.cs");
        exec("./data/init.cs");
        exec("./rankServer.cs");
        initServer();
        if ($Server::Dedicated)
        {
            initDedicated();
        }
        else
        {
            initClient();
        }
    }

    function onExit()
    {
        echo("Exporting client prefs");
        export("$pref::*", "./client/prefs.cs", False);
        echo("Exporting server prefs");
        export("$Pref::Server::*", "./server/prefs.cs", False);
        BanList::export("./server/banlist.cs");
        Parent::onExit();
    }
};

activatePackage(fps);
