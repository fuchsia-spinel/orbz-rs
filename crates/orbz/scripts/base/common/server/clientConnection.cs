function GameConnection::onConnect(%client, %name, %rankServerId, %rank)
{
    messageClient(%client, 'MsgConnectionError', "", $Pref::Server::ConnectionError);
    sendLoadInfoToClient(%client);
    %client.isAdmin = 0;
    %client.isSuperAdmin = 0;
    if (%client.getAddress() $= "local")
    {
        %client.isAdmin = 1;
        %client.isSuperAdmin = 1;
    }
    %client.guid = 0;
    addToServerGuidList(%client.guid);
    %client.gender = "Male";
    %client.armor = "Light";
    %client.race = "Human";
    %client.skin = addTaggedString("base");
    %client.setPlayerName(%name);
    %client.score = 0;
    %client.points = 0;
    %client.spectator = 1;
    %client.rankServerId = %rankServerId;
    %client.rank = 0;
    %client.isHost = 0;
    if (%client.isAIControlled())
    {
        $Server::BotCount++;
    }
    else
    {
        $Server::PlayerCount++;
        %client.isHost = $Server::PlayerCount == 1;
    }
    %client.readyStatus = 1;
    updateServerPlayerList();
    updatePlayerRanks();
    $instantGroup = ServerGroup;
    $instantGroup = MissionCleanup;
    echo("CADD: " @ %client @ " " @ %client.getAddress());
    %count = ClientGroup.getCount();
    for (%cl = 0; %cl < %count; %cl++)
    {
        %other = ClientGroup.getObject(%cl);
        if (%other != %client)
        {
            messageClient(%client, 'MsgClientJoin', "", %other.name, %other.rank, %other, %other.sendGuid, %other.isHost, %other.isAIControlled(), %other.readyStatus, %other.spectator, %other.score, 0);
        }
    }
    messageClient(%client, 'MsgClientJoin', '', %client.name, %client.rank, %client, %client.sendGuid, %client.isHost, %client.isAIControlled(), %client.readyStatus, %client.spectator, %client.score, 1);
    %msg = '%1 joined the game.';
    if (%client.isAIControlled())
    {
        %msg = "";
    }
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    messageAllExcept(%client, -1, 'MsgClientJoin', %msg, %rawName, %client.rank, %client, %client.sendGuid, %client.isHost, %client.isAIControlled(), %client.readyStatus, %client.spectator, %client.score, 0);
    if ($Server::Dedicated && $Server::PlayerCount == 1)
    {
        %client.newHostName = %rawName;
    }
    if ($missionRunning)
    {
        %client.loadMission();
    }
}

function GameConnection::setPlayerName(%client, %name)
{
    %client.sendGuid = 0;
    %name = stripTrailingSpaces(strToPlayerName(%name));
    if (strlen(%name) < 3)
    {
        %name = "Player";
    }
    if (!isNameUnique(%name))
    {
        %isUnique = 0;
        %suffix = 1;
        while (!%isUnique)
        {
            %nameTry = %name @ "." @ %suffix;
            %isUnique = isNameUnique(%nameTry);
            %suffix++;
        }
        %name = %nameTry;
    }
    %client.nameBase = %name;
    %client.name = addTaggedString("\x10\x0c" @ %name @ "\x11");
}

function isNameUnique(%name)
{
    %count = ClientGroup.getCount();
    for (%i = 0; %i < %count; %i++)
    {
        %test = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%test.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (strcmp(%name, %rawName) == 0)
        {
            return 0;
        }
    }
    return 1;
}

function GameConnection::onDrop(%client, %unused)
{
    %client.onClientLeaveGame();
    removeFromServerGuidList(%client.guid);
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    %msg = '%1 has left the game.';
    if (%client.isAIControlled())
    {
        %msg = "";
    }
    messageAllExcept(%client, -1, 'MsgClientDrop', %msg, %rawName, %client);
    removeTaggedString(%client.name);
    echo("CDROP: " @ %client @ " " @ %client.getAddress());
    if (%client.isAIControlled())
    {
        $Server::BotCount--;
    }
    else
    {
        $Server::PlayerCount--;
    }
    schedule(0, 0, updateServerPlayerList);
    if (!%client.isAIControlled() && $Server::PlayerCount == 0 && $Server::Dedicated)
    {
        schedule(0, 0, "resetServerDefaults");
    }
}

function GameConnection::startMission(%this)
{
    commandToClient(%this, 'MissionStart', $missionSequence);
}

function GameConnection::endMission(%this)
{
    commandToClient(%this, 'MissionEnd', $missionSequence);
}

function GameConnection::syncClock(%client, %time)
{
    commandToClient(%client, 'syncClock', %time);
}

function GameConnection::incScore(%this, %delta)
{
    %this.score += %delta;
    messageAll('MsgClientScoreChanged', "", %this.score, %this);
}

function updateServerPlayerList()
{
    if ($Server::ServerType !$= "MultiPlayer")
    {
        return;
    }
    %playerString = "";
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (%playerString !$= "")
        {
            %playerString = %playerString @ "\t";
        }
        %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (%client.isAIControlled())
        {
            %rawName = "* " @ %rawName;
        }
        %rank = "";
        if (%client.rank > 0)
        {
            %rank = %client.rank;
        }
        %playerString = %playerString @ %rawName @ "\t" @ %rank;
    }
    $Server::MissionName = %playerString;
    // the master lists the player count: tell it now rather than at the next two-minute beat
    schedule(800, 0, refreshMasterServerList);
}

$updatePlayerRanksAgain = 0;

function updatePlayerRanks()
{
    if (rankServer.queryInProgress)
    {
        $updatePlayerRanksAgain = 1;
        return;
    }
    %players = "";
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (%client.rankServerId !$= "")
        {
            if (%players !$= "")
            {
                %players = %players @ "^";
            }
            %players = %players @ %client.rankServerId;
        }
    }
    if (%players !$= "")
    {
        rankServer.getRanks(%players, "updatePlayerRanksCallback();");
    }
    else
    {
        rankServer.retValue = 0;
        updatePlayerRanksCallback();
    }
}

function updatePlayerRanksCallback()
{
    updateClientRanks();
    if ($updatePlayerRanksAgain)
    {
        $updatePlayerRanksAgain = 0;
        updatePlayerRanks();
    }
    updateServerPlayerList();
}

function updateClientRanks()
{
    %success = getSection(rankServer.retValue, 0, "^");
    if (!%success)
    {
        return;
    }
    %cont = 1;
    %p = 1;
    while (%cont)
    {
        %id = getSection(rankServer.retValue, %p, "^");
        %p++;
        %rank = getSection(rankServer.retValue, %p, "^");
        %p++;
        if (%id $= "")
        {
            %cont = 0;
        }
        else
        {
            for (%i = 0; %i < ClientGroup.getCount(); %i++)
            {
                %client = ClientGroup.getObject(%i);
                if (%client.rankServerId == %id)
                {
                    %client.rank = %rank;
                    messageAll('MsgClientRank', "", %client, %client.rank);
                }
            }
        }
    }
}
