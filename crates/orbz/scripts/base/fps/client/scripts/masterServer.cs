function masterServer_query(%callback, %maxPing, %filterFlags, %status, %network, %version)
{
    if (%network $= "")
    {
        %network = "Any";
    }
    if (%version $= "")
    {
        %version = "Any";
    }
    $masterServer_callback = %callback;
    $masterServer_maxPing = %maxPing;
    $masterServer_filterFlags = %filterFlags;
    $masterServer_status = %status;
    $masterServer_queryInProgress = 1;
    $masterServer_network = %network;
    $masterServer_version = %version;
    $masterServer_count = 0;
    %c = 0;
    %clearList = 1;
    if (%network $= "Internet" || %network $= "Any")
    {
        $masterServer_command[%c] = "masterServer_queryInternet(Orbz, " @ %clearList @ ");";
        %c++;
    }
    if (%network $= "LAN" || %network $= "Any")
    {
        $masterServer_command[%c] = "masterServer_queryLAN(Orbz, " @ %clearList @ ");";
        %clearList = 0;
        %c++;
    }
    $masterServer_commandCount = %c;
    $masterServer_commandIndex = 0;
    masterServer_processCommand();
}

function masterServer_processCommand()
{
    if ($masterServer_commandIndex < $masterServer_commandCount)
    {
        %i = $masterServer_commandIndex;
        $masterServer_commandIndex++;
        eval($masterServer_command[%i]);
    }
    else
    {
        $masterServer_lastError = 0;
        eval($masterServer_callback);
        $masterServer_queryInProgress = 0;
    }
}

function masterServer_queryLAN(%gameType, %clearList)
{
    queryLanServers(28000, 0, %gameType, $masterServer_status, 0, 100, 100, 2, $masterServer_maxPing, 100, $masterServer_filterFlags, %clearList);
}

function masterServer_queryInternet(%gameType, %clearList)
{
    queryMasterServer(0, %gameType, $masterServer_status, 0, 100, 100, 2, $masterServer_maxPing, 100, $masterServer_filterFlags, %clearList);
}

function masterServer_cancelQuery()
{
    cancelServerQuery();
    $masterServer_queryInProgress = 0;
}

function masterServer_isQueryPending()
{
    return $masterServer_queryInProgress;
}

function masterServer_isCompatibleVersion(%version)
{
    %v1 = mFloor(%version / 10);
    %v2 = mFloor(getVersionNumber() / 10);
    return %v1 == %v2;
}

function masterServer_storeResults()
{
    // The game's own list (getServerCount) holds everything found so far, the Internet and LAN answers of one search together, and it
    // merges one game found under two addresses into a single entry. The entry can move to the other address when the next
    // answer arrives (the LAN address replaces the master's outside one: it has a real ping), so what an earlier pass stored
    // is rebuilt from it rather than added to, or that game would be listed twice.
    $masterServer_count = 0;
    for (%i = 0; %i < getServerCount(); %i++)
    {
        setServerInfo(%i);
        %index = -1;
        for (%j = 0; %j < $masterServer_count; %j++)
        {
            if ($ServerInfo::Address $= $masterServer_address[%j])
            {
                %index = %j;
            }
        }
        %compatibleVersion = 1;
        if ($masterServer_version !$= "Any")
        {
            %compatibleVersion = masterServer_isCompatibleVersion($ServerInfo::Version);
        }
        if (%index == -1 && %compatibleVersion)
        {
            %index = $masterServer_count;
            $masterServer_count++;
        }
        masterServer_record(%index);
    }
}

function masterServer_record(%i)
{
    $masterServer_gameType[%i] = $ServerInfo::GameType;
    $masterServer_version[%i] = $ServerInfo::Version;
    $masterServer_name[%i] = $ServerInfo::Name;
    $masterServer_address[%i] = $ServerInfo::Address;
    $masterServer_password[%i] = $ServerInfo::Password;
    $masterServer_ping[%i] = $ServerInfo::Ping;
    $masterServer_status[%i] = $ServerInfo::MissionType;
    $masterServer_players[%i] = $ServerInfo::MissionName;
    $masterServer_playerCount[%i] = $ServerInfo::PlayerCount;
    $masterServer_maxPlayers[%i] = $ServerInfo::MaxPlayers;
    $masterServer_platform[%i] = $ServerInfo::Info;
    $masterServer_cpu[%i] = $ServerInfo::CPUSpeed;
}

function onServerQueryStatus(%status, %unused1, %unused2)
{
    if (%status $= "error")
    {
        $masterServer_lastError = 1;
        eval($masterServer_callback);
        $masterServer_queryInProgress = 0;
        return;
    }
    if (%status !$= "done")
    {
        return;
    }
    if (!$masterServer_queryInProgress)
    {
        return;
    }
    masterServer_storeResults();
    masterServer_processCommand();
}
