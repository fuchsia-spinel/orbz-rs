function portInit(%port)
{
    for (%failCount = 0; %failCount < 10 && !setNetPort(%port); %failCount++)
    {
        echo("Port init failed on port " @ %port @ " trying next port.");
        %port++;
    }
}

function createServer(%serverType, %mission)
{
    destroyServer();
    $missionSequence = 0;
    $Server::PlayerCount = 0;
    $Server::BotCount = 0;
    $Server::ServerType = %serverType;
    if ($Pref::Server::MaxPlayers > 10)
    {
        echo("MaxPlayers exceeded limit (10), setting to 10");
        $Pref::Server::MaxPlayers = 10;
    }
    if (%serverType $= "MultiPlayer")
    {
        echo("Starting multiplayer mode");
        portInit($Pref::Server::Port);
        allowConnections(1);
        if ($Pref::Server::DisplayOnMaster !$= "Never")
        {
            schedule(0, 0, startHeartbeat);
        }
    }
    $ServerGroup =     new SimGroup(ServerGroup);;
    onServerCreated();
    if (%mission !$= "")
    {
        loadMission(%mission, 1);
    }
}

function destroyServer()
{
    $Server::ServerType = "";
    $missionRunning = 0;
    allowConnections(0);
    stopHeartbeat();
    onServerDestroyed();
    if (isObject(MissionGroup))
    {
        MissionGroup.delete();
    }
    if (isObject(MissionCleanup))
    {
        MissionCleanup.delete();
    }
    if (isObject($ServerGroup))
    {
        $ServerGroup.delete();
    }
    while (ClientGroup.getCount())
    {
        %client = ClientGroup.getObject(0);
        %client.delete();
    }
    $Server::GuidList = "";
    deleteDataBlocks();
    echo("Exporting server prefs...");
    export("$Pref::Server::*", "~/server/serverprefs.cs", 0);
    purgeResources();
}

function resetServerDefaults()
{
    echo("Resetting server defaults...");
    %count = ClientGroup.getCount();
    %i < 0;
    while (%i < %count)
    {
        ClientGroup.getObject(0).delete();
        %i++;
    }
    exec("~/defaults.cs");
    exec("~/server/serverprefs.cs");
    if ($ServerPrefFile !$= "" && $ServerPrefFile !$= "~/server/serverprefs.cs")
    {
        exec($ServerPrefFile);
    }
    if ($Pref::Server::MaxPlayers > 10)
    {
        echo("MaxPlayers exceeded limit (10), setting to 10");
        $Pref::Server::MaxPlayers = 10;
    }
    loadMission($Server::MissionFile);
}

function addToServerGuidList(%guid)
{
    %count = getFieldCount($Server::GuidList);
    for (%i = 0; %i < %count; %i++)
    {
        if (getField($Server::GuidList, %i) == %guid)
        {
            return;
        }
    }
    $Server::GuidList = $Server::GuidList $= "" ? %guid : $Server::GuidList TAB %guid;
}

function removeFromServerGuidList(%guid)
{
    %count = getFieldCount($Server::GuidList);
    for (%i = 0; %i < %count; %i++)
    {
        if (getField($Server::GuidList, %i) == %guid)
        {
            $Server::GuidList = removeField($Server::GuidList, %i);
            return;
        }
    }
}

function onServerInfoQuery()
{
    return "Doing Ok";
}
