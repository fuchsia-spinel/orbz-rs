exec("./defaults.cs");

function initCommon()
{
    setRandomSeed();
    exec("./client/canvas.cs");
    exec("./client/audio.cs");
}

function initBaseClient()
{
    exec("./client/message.cs");
    exec("./client/mission.cs");
    exec("./client/missionDownload.cs");
    exec("./client/actionMap.cs");
    exec("./editor/editor.cs");
}

function initBaseServer()
{
    exec("./server/audio.cs");
    exec("./server/server.cs");
    exec("./server/message.cs");
    exec("./server/commands.cs");
    exec("./server/missionInfo.cs");
    exec("./server/missionLoad.cs");
    exec("./server/missionDownload.cs");
    exec("./server/clientConnection.cs");
    exec("./server/kickban.cs");
    exec("./server/game.cs");
}

package common
{
    function displayHelp()
    {
        Parent::displayHelp();
        error("Common Mod options:\n" @ "  -fullscreen            Starts game in full screen mode\n" @ "  -windowed              Starts game in windowed mode\n" @ "  -autoVideo             Auto detect video, but prefers OpenGL\n" @ "  -openGL                Force OpenGL acceleration\n" @ "  -directX               Force DirectX acceleration\n" @ "  -voodoo2               Force Voodoo2 acceleration\n" @ "  -noSound               Starts game without sound\n" @ "  -prefs <configFile>    Exec the config file\n");
    }

    function parseArgs()
    {
        Parent::parseArgs();
        for (%i = 1; %i < $Game::argc; %i++)
        {
            %arg = $Game::argv[%i];
            %nextArg = $Game::argv[%i + 1];
            %hasNextArg = $Game::argc - %i > 1;
            if (%arg $= "-fullscreen")
            {
                $pref::Video::fullScreen = 1;
                $argUsed[%i]++;
            }
            else if (%arg $= "-windowed")
            {
                $pref::Video::fullScreen = 0;
                $argUsed[%i]++;
            }
            else if (%arg $= "-noSound")
            {
                error("no support yet");
                $argUsed[%i]++;
            }
            else if (%arg $= "-openGL")
            {
                $pref::Video::displayDevice = "OpenGL";
                $argUsed[%i]++;
            }
            else if (%arg $= "-directX")
            {
                $pref::Video::displayDevice = "D3D";
                $argUsed[%i]++;
            }
            else if (%arg $= "-voodoo2")
            {
                $pref::Video::displayDevice = "Voodoo2";
                $argUsed[%i]++;
            }
            else if (%arg $= "-autoVideo")
            {
                $pref::Video::displayDevice = "";
                $argUsed[%i]++;
            }
            else if (%arg $= "-monitorOne")
            {
                $pref::Video::monitorNum = 1;
                $argUsed[%i]++;
            }
            else if (%arg $= "-monitorTwo")
            {
                $pref::Video::monitorNum = 2;
                $argUsed[%i]++;
            }
            else if (%arg $= "-autoMonitor")
            {
                $pref::Video::monitorNum = 0;
                $argUsed[%i]++;
            }
            else if (%arg $= "-prefs")
            {
                $argUsed[%i]++;
                if (%hasNextArg)
                {
                    $ServerPrefFile = %nextArg;
                    exec($ServerPrefFile, 1, 1);
                    $argUsed[%i + 1]++;
                    %i++;
                }
                else
                {
                    error("Error: Missing Command Line argument. Usage: -prefs <path/script.cs>");
                }
            }
        }
    }

    function onStart()
    {
        Parent::onStart();
        echo("\n--------- Initializing MOD: Common ---------");
        initCommon();
    }

    function onExit()
    {
        echo("Exporting client prefs");
        export("$pref::*", "./client/prefs.cs", False);
        echo("Exporting server prefs");
        export("$Pref::Server::*", "./server/serverprefs.cs", False);
        BanList::export("./server/banlist.cs");
        OpenALShutdown();
        Parent::onExit();
    }
};

activatePackage(common);
