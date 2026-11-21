function onServerCreated()
{
    $Game::startTime = 0;
    $Game::courseIndex = 0;
    $Game::nbrTargets = 0;
    $Game::matchOver = 0;
    $Game::totalRounds = 1;
    $Game::currentRound = 0;
    $Game::missionFileName = "";
    $Game::matchInProgress = 0;
    $Game::roundInProgress = 0;
    $Game::aiStart = 0;
    $Game::orbIndex = 0;
    $Game::timeLimit = 0;
    $Game::pointLimit = 0;
    if ($Server::ServerType $= "MultiPlayer")
    {
        $Game::tutorialMode = 0;
    }
    $Server::GameType = "Orbz";
    $Game::courseIndex = $pref::Server::courseIndex;
    if ($Game::courseIndex $= "")
    {
        $Game::courseIndex = 0;
    }
    if ($platform $= "macos")
    {
        $Pref::Server::Info = "Mac";
    }
    else if ($platform $= "windows")
    {
        $Pref::Server::Info = "Windows";
    }
    else if ($platform $= "x86Unix")
    {
        $Pref::Server::Info = $platformUnixType;
    }
    else
    {
        $Pref::Server::Info = "Unknown";
    }
    exec("./audioProfiles.cs");
    exec("./camera.cs");
    exec("./staticShape.cs");
    exec("./weather.cs");
    exec("./emitters.cs");
    exec("./target.cs");
    exec("./ball.cs");
    exec("./lights.cs");
    exec("./powerups.cs");
    exec("./voice.cs");
}

function onServerDestroyed()
{
    if ($Game::matchInProgress)
    {
        endRound(1);
    }
}

function onMissionLoaded()
{
    if ($Server::MissionFile $= "fps/data/missions/lobby.mis")
    {
        $Server::MissionType = "Lobby";
    }
    else
    {
        $Server::MissionType = "In Progress";
        $Server::roundChecks = 0;
        checkForRoundStart();
    }
}

function onMissionEnded()
{
    cancel($Game::roundStartSchedule);
}

function checkForRoundStart()
{
    if (!$Game::matchInProgress)
    {
        return;
    }
    %readyToStart = 1;
    %waitingFor = "";
    $Server::roundChecks++;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
        if (!%client.courseLoaded && !%client.isAIControlled())
        {
            %waitingFor = %waitingFor @ %rawName @ ", ";
            %readyToStart = 0;
        }
    }
    if (%readyToStart)
    {
        startRound();
    }
    else
    {
        if ($Server::roundChecks > 60)
        {
            for (%i = 0; %i < ClientGroup.getCount(); %i++)
            {
                if (!ClientGroup.getObject(%i).courseLoaded && !ClientGroup.getObject(%i).isHost)
                {
                    schedule(100, 0, kick, ClientGroup.getObject(%i));
                }
            }
        }
        else
        {
            echo("Waiting for " @ %waitingFor @ " (" @ 60 - $Server::roundChecks @ " seconds till kick)");
        }
        $Game::roundStartSchedule = schedule(1000, 0, checkForRoundStart);
    }
}

$nbrBallColors = 7;
$ballColor[0] = "1 0 0";
$ballColor[1] = "0 1 0";
$ballColor[2] = "0 0 1";
$ballColor[3] = "1 1 0";
$ballColor[4] = "0 1 1";
$ballColor[5] = "1 0 1";
$ballColor[6] = "1 0.75 0.25";

function startMatch(%fileName, %nbrRounds, %courseImage, %timeLimit, %pointLimit, %loadRound)
{
    $Game::matchInProgress = 1;
    $Game::missionFileName = %fileName;
    $Game::courseImage = %courseImage;
    $Game::totalRounds = %nbrRounds;
    $Game::currentRound = 0;
    $Game::timeLimit = %timeLimit;
    $Game::pointLimit = %pointLimit;
    $Game::startTime = 0;
    $Game::botsInMatch = 0;
    %ballColorIndex = 0;
    %ballModelIndex = 0;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        %client.totalTargetsHit = 0;
        %client.score = 0;
        if (%client.isAIControlled())
        {
            $Game::botsInMatch = 1;
        }
        messageAll('MsgClientScore', "", %client, %client.score);
        if (%client.orbIndex $= "")
        {
            if (!%client.isAIControlled())
            {
                %client.orbIndex = $Game::orbIndex;
            }
            else
            {
                %client.orbIndex = getRandom($nbrBallModels - 8);
            }
        }
        if (%client.orbIndex >= $nbrBallModels)
        {
            %client.orbIndex = 0;
        }
        %client.ballModel = "ballDataBlock" @ %client.orbIndex;
        %client.ballColor = $ballColor[%ballColorIndex];
        %ballColorIndex++;
        if (%ballColorIndex == $nbrBallColors)
        {
            %ballColorIndex = 0;
        }
        %client.spectator = !%client.readyStatus;
        messageAll('MsgClientSpectator', "", %client, %client.spectator);
    }
    if (%loadRound)
    {
        loadNextRound();
    }
    else
    {
        $Game::currentRound = 1;
    }
}

function endMatch(%aborted)
{
    $Game::matchInProgress = 0;
    if (!%aborted)
    {
        if ($Server::ServerType $= "SinglePlayer")
        {
            recordChallenge();
        }
        else
        {
            sendMatchResults();
        }
    }
    messageAll('MsgClientMatchOver', "", %aborted);
    if ($Server::ServerType $= "MultiPlayer" && $Pref::Server::BotAutoLevel)
    {
        %highScore = 0;
        %highScoreClient = "";
        %lowScore = 100000;
        %lowScoreClient = "";
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            %client = ClientGroup.getObject(%i);
            if (%client.score < %lowScore)
            {
                %lowScore = %client.score;
                %lowScoreClient = %client;
            }
            if (%client.score > %highScore)
            {
                %highScore = %client.score;
                %highScoreClient = %client;
            }
        }
        if (%highScoreClient !$= "")
        {
            if (%highScoreClient.isAIControlled())
            {
                %highScoreClient.setLevel(%highScoreClient.level - 1);
            }
        }
        if (%lowScoreClient !$= "")
        {
            if (%lowScoreClient.isAIControlled())
            {
                %lowScoreClient.setLevel(%lowScoreClient.level + 1);
            }
        }
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            %client = ClientGroup.getObject(%i);
            if (%client.isAIControlled())
            {
                %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
                echo(%rawName @ " = " @ %client.level);
            }
        }
    }
    if ($Server::ServerType $= "SinglePlayer")
    {
        $Game::returnSchedule = schedule(8000, 0, messageAll, 'MsgClientReturningToMainMenu', "");
    }
    else if (!%aborted)
    {
        $Game::returnSchedule = schedule(8000, 0, returnClientsToLobby);
    }
}

function startRound(%restart)
{
    if (%restart $= "")
    {
        %restart = 0;
    }
    $Game::roundInProgress = 1;
    prepPowerups();
    prepStartingPlatforms();
    prepTargets();
    prepBonusTargets();
    %groupName = "MissionGroup/targets";
    %group = nameToID(%groupName);
    if (%group != -1)
    {
        $Game::nbrTargets = %group.getCount();
    }
    else
    {
        $Game::nbrTargets = 0;
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (!%client.spectator)
        {
            %client.powerupDepleted();
            %client.storedPowerup = "";
            %transform = selectStartingLocation();
            if (!%client.isAIControlled())
            {
                %client.Camera.setTransform(%transform);
            }
            %client.aiming = 0;
            %z = getWord(%transform, 2);
            %z -= 4;
            %transform = setWord(%transform, 2, %z);
            %ballPosition = getWords(%transform, 0, 2);
            %client.Ball =             new Ball()
            {
                dataBlock = %client.ballModel;
                client = %client;
                position = %ballPosition;
                color = %client.ballColor;
                outOfBounds = "0";
            };;
            %client.Ball.setShapeName(%client.name);
            %client.Ball.freeze(1);
            if (!%client.isAIControlled())
            {
                %client.Camera.setTargetObject(%client.Ball);
            }
            MissionCleanup.add(%client.Ball);
            %client.firstShotOfRound = 1;
            %client.freezeFrame = 0;
            %client.conTargHit = 0;
            messageClient(%client, 'MsgClientConTargHit', '', %this.conTargHit);
        }
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (!%client.spectator)
        {
            messageClient(%client, 'MsgClientStartRound', "", $Game::currentRound, $Game::totalRounds, $Game::timeLimit, %restart);
        }
    }
    if ($Game::tutorialMode)
    {
        handleCountdown(1);
        handleCountdown(0);
    }
    else
    {
        $Game::countdownSchedule1 = schedule(2500, 0, handleCountdown, 1);
        $Game::countdownSchedule2 = schedule(6500, 0, handleCountdown, 0);
    }
}

function handleCountdown(%start)
{
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (!%client.spectator)
        {
            if (!%client.isAIControlled())
            {
                %client.aimFrom(%client.Camera.getTransform());
            }
            else
            {
                // a bot has no camera: it aims from its ball, and this is what starts its shooting
                %client.aimFrom(%client.Ball.getAimFromPosition());
            }
        }
        if (!$Game::tutorialMode)
        {
            messageClient(%client, 'MsgClientCountdown', "", %start);
        }
    }
    if (!%start)
    {
        $Game::startTime = $Sim::Time;
        if ($Game::tutorialMode)
        {
            initTutorial();
        }
        else
        {
            showBonusTarget();
            initPowerups();
        }
        if ($Game::timeLimit > 0)
        {
            $Game::timeWarningSchedule = schedule((($Game::timeLimit * 60) - 10) * 1000, 0, endRoundWarning);
            $Game::timeLimitSchedule = schedule($Game::timeLimit * 60000, 0, endRound, 0);
        }
        $Game::aiStart = 1;
    }
}

function loadNextRound()
{
    $Game::currentRound++;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        messageClient(%client, 'MsgClientLoadingCourse', "", $Game::courseImage, $Game::currentRound, %client.spectator, $Server::ServerType $= "SinglePlayer", $Game::tutorialMode);
    }
    schedule(500, 0, loadNextRound2);
}

function loadNextRound2()
{
    resetMission();
    loadMission($Game::missionFileName, 1);
}

function endRoundWarning()
{
    messageAll('MsgClientEndRoundWarning', "");
}

function endRound(%aborted)
{
    if (!$Game::matchInProgress)
    {
        return;
    }
    $Game::roundInProgress = 0;
    $Game::aiStart = 0;
    clearTimers();
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (!%client.spectator)
        {
            %client.powerupDepleted();
            %client.storedPowerup = "";
            commandToClient(%client, 'setWaterState', 0);
        }
    }
    if ($Game::currentRound == $Game::totalRounds || %aborted)
    {
        endMatch(%aborted);
    }
    else
    {
        messageAll('MsgClientRoundComplete', "");
        cancel($Game::loadNextRoundTimer);
        $Game::loadNextRoundTimer = schedule(8000, 0, loadNextRound);
    }
}

function selectStartingLocation()
{
    %groupName = "MissionGroup/startingPlatforms";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        error("Unable to locate startingPlatforms group in the mission file!");
        return;
    }
    %count = %group.getCount();
    if (%count == 0)
    {
        error("There are no starting platforms defined in the mission file!");
        return;
    }
    %allUsed = 1;
    for (%i = 0; %i < %count; %i++)
    {
        if (%group.getObject(%i).used $= "")
        {
            %group.getObject(%i).used = 0;
        }
        if (!%group.getObject(%i).used)
        {
            %allUsed = 0;
        }
    }
    if (%allUsed)
    {
        for (%i = 0; %i < %count; %i++)
        {
            %group.getObject(%i).used = 0;
        }
    }
    %platform = "";
    %cont = 1;
    while (%cont)
    {
        %i = getRandom(%count - 1);
        %platform = %group.getObject(%i);
        if (!%platform.used)
        {
            %cont = 0;
        }
    }
    %platform.used = 1;
    %transform = %platform.getTransform();
    %z = getWord(%transform, 2);
    %z += 5;
    %transform = setWord(%transform, 2, %z);
    return %transform;
}

function isMemberOfGroup(%obj, %groupName)
{
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return 0;
    }
    %count = %group.getCount();
    for (%i = 0; %i < %count; %i++)
    {
        if (%obj $= %group.getObject(%i))
        {
            return 1;
        }
    }
    return 0;
}

function initPowerups()
{
    %groupName = "MissionGroup/powerups";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    %count = %group.getCount();
    if (%count == 0)
    {
        return;
    }
    for (%i = 0; %i < %count; %i++)
    {
        %obj = %group.getObject(%i);
        spawnPowerup(%obj);
    }
}

function chooseNewPowerup(%object)
{
    %singlePlayer = ClientGroup.getCount() == 1;
    if (%object.nbrPowerups $= "")
    {
        %nbrPowerups = 0;
    }
    else
    {
        %nbrPowerups = %object.nbrPowerups;
    }
    %newPowerup = "";
    if (%nbrPowerups == 0)
    {
        %c = 7;
        if (%singlePlayer)
        {
            %c = 4;
        }
        %index = getRandom(%c);
        if (%index == 0)
        {
            %newPowerup = DemagnetizerPowerup;
        }
        else if (%index == 1)
        {
            %newPowerup = FloaterPowerup;
        }
        else if (%index == 2)
        {
            %newPowerup = MoneyBallPowerup;
        }
        else if (%index == 3)
        {
            %newPowerup = StickyBallPowerup;
        }
        else if (%index == 4)
        {
            %newPowerup = SuperShotPowerup;
        }
        else if (%index == 5)
        {
            %newPowerup = FreezeFramePowerup;
        }
        else if (%index == 6)
        {
            %newPowerup = TeleporterPowerup;
        }
        else if (%index == 7)
        {
            %newPowerup = GooberPowerup;
        }
    }
    else
    {
        %nbrPowerups = 0;
        for (%i = 0; %i < %object.nbrPowerups; %i++)
        {
            %record = 1;
            if (%singlePlayer && (%object.powerup[%i] $= "FreezeFramePowerup" || %object.powerup[%i] $= "TeleporterPowerup" || %object.powerup[%i] $= "GooberPowerup"))
            {
                %record = 0;
            }
            if (%record)
            {
                %tmpPowerup[%nbrPowerups] = %object.powerup[%i];
                %tmpChance[%nbrPowerups] = %object.chance[%i];
                %nbrPowerups++;
            }
        }
        %totalChance = 0;
        for (%i = 0; %i < %nbrPowerups; %i++)
        {
            %totalChance += %tmpChance[%i];
        }
        if (%totalChance == 0)
        {
            %index = getRandom(%nbrPowerups - 1);
        }
        else
        {
            %rnd = getRandom(%totalChance - 1) + 1;
            %index = 0;
            for (%thisChance = %tmpChance[%index]; %rnd > %thisChance && %index < %nbrPowerups; %thisChance += %tmpChance[%index])
            {
                %index++;
            }
        }
        %newPowerup = %tmpPowerup[%index];
    }
    return %newPowerup;
}

function spawnPowerup(%object)
{
    if (%object.isHidden())
    {
        %object.hide(0);
        %object.startFade(300, 0, 0);
    }
    %newPowerup = chooseNewPowerup(%object);
    if (%newPowerup !$= %object.powerup)
    {
        %object.setSkinName(%newPowerup.skin);
        %object.setRadarIcon(%newPowerup.radarIcon);
        %object.powerup = %newPowerup;
        messageAll('MsgClientPowerupChange', "", %object.powerup.name);
    }
    %object.cyclePowerupTimer = schedule(30000, 0, spawnPowerup, %object);
}

function clearTimers()
{
    %groupName = "MissionGroup/powerups";
    %group = nameToID(%groupName);
    if (%group != -1)
    {
        for (%i = 0; %i < %group.getCount(); %i++)
        {
            cancel(%group.getObject(%i).cyclePowerupTimer);
            %group.getObject(%i).cyclePowerupTimer = "";
        }
    }
    cancel($Game::bonusTargetTimer);
    cancel($Game::timeWarningSchedule);
    cancel($Game::timeLimitSchedule);
    cancel($Game::countdownSchedule1);
    cancel($Game::countdownSchedule2);
    cancel($Game::loadNextRoundTimer);
}

function prepPowerups()
{
    %groupName = "MissionGroup/powerups";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %powerup = %group.getObject(%i);
        %powerup.powerup = "";
        %powerup.cyclePowerupTimer = "";
    }
}

function prepStartingPlatforms()
{
    %groupName = "MissionGroup/startingPlatforms";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %platform = %group.getObject(%i);
        %platform.used = 0;
    }
}

function prepTargets()
{
    %groupName = "MissionGroup/targets";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %target = %group.getObject(%i);
        %target.setSkinName(%target.dataBlock.skin);
        %target.hide(0);
        %target.startFade(300, 0, 0);
    }
}

function prepBonusTargets()
{
    %groupName = "MissionGroup/bonusTargets";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    for (%i = 0; %i < %group.getCount(); %i++)
    {
        %target = %group.getObject(%i);
        %target.hide(1);
        %target.activateAmbientEmitter(0);
        %target.setSkinName(%target.dataBlock.skin);
    }
}

function showBonusTarget(%excludeObject)
{
    if ($Server::ServerType $= "SinglePlayer")
    {
        return;
    }
    %minTargetCount = mCeil(nameToID("MissionGroup/targets").getCount() * 0.1);
    if ($Game::nbrTargets <= %minTargetCount)
    {
        return;
    }
    %groupName = "MissionGroup/bonusTargets";
    %group = nameToID(%groupName);
    if (%group == -1)
    {
        return;
    }
    %count = %group.getCount();
    for (%target = %excludeObject; %target == %excludeObject; %target = %group.getObject(getRandom(%count - 1)))
    {
    }
    if (%target.nextTargetPoints !$= "")
    {
        %target.targetPoints = %target.nextTargetPoints;
        %target.nextTargetPoints = "";
    }
    %target.hide(0);
    %target.startFade(300, 0, 0);
    %target.activateAmbientEmitter(1);
    %target.playAudio(1, bonusAppearAudioProfile);
    cancel($Game::bonusTargetTimer);
    $Game::bonusTargetTimer = schedule(30000, 0, updateBonusTarget, %target);
}

function updateBonusTarget(%currentTarget)
{
    if (!$Game::roundInProgress)
    {
        return;
    }
    if (!%currentTarget.isHidden())
    {
        %currentTarget.startFade(300, 0, 1);
        %currentTarget.schedule(300, hide, 1);
    }
    else
    {
        %currentTarget = "";
    }
    showBonusTarget(%currentTarget);
}

function returnClientsToLobby(%except)
{
    if (%except $= "")
    {
        messageAll('MsgClientReturningToLobby', "");
    }
    else
    {
        messageAllExcept(%except, -1, 'MsgClientReturningToLobby', "");
    }
    resetMission();
    loadMission("fps/data/missions/lobby.mis", 1);
}

function setHost(%newHost)
{
    %existingHost = -1;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        if (ClientGroup.getObject(%i).isHost)
        {
            %existingHost = ClientGroup.getObject(%i);
        }
    }
    if (%existingHost == -1)
    {
        return;
    }
    %newHost.isHost = 1;
    %newHost.readyStatus = 1;
    %existingHost.isHost = 0;
    %existingHost.readyStatus = 1;
    %rawName = stripChars(detag(getTaggedString(%newHost.name)), "\x10\x11\x07\x0b\x0c\x0e");
    messageAll('MsgClientHost', %rawName @ " is now the host.", %newHost);
    messageAll('MsgClientReadyStatus', "", %newHost, %newHost.readyStatus);
    messageAll('MsgClientReadyStatus', "", %existingHost, %existingHost.readyStatus);
    if ($Game::matchInProgress)
    {
        %newHostName = %rawName;
    }
    else
    {
        %newHostName = "";
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        ClientGroup.getObject(%i).newHostName = %newHostName;
    }
}

function postMatchResponse()
{
    %success = getSection(rankServer.retValue, 0, "^");
    if (!%success)
    {
        %errorCode = getSection(rankServer.retValue, 1, "^");
        error("Failed to post match results!  Error code = " @ %errorCode @ ".");
    }
    updatePlayerRanks();
}

function sendMatchResults()
{
    %scores = "";
    %players = 0;
    %registeredPlayers = 0;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        %client = ClientGroup.getObject(%i);
        if (!%client.spectator)
        {
            %players++;
            %id = 0;
            if (%client.rankServerId !$= "")
            {
                %id = %client.rankServerId;
                %registeredPlayers++;
            }
            if (%scores !$= "")
            {
                %scores = %scores @ "^";
            }
            %scores = %scores @ %id @ "^" @ %client.score @ "^" @ %client.totalTargetsHit;
        }
    }
    %duration = mFloor($Sim::Time - $Game::startTime);
    // a bot in the match (now, or at any time since it began) means no ranking: there is no fair way to rate people against it
    if ($Game::botsInMatch)
    {
        echo("Match results not posted: a bot played.");
        return;
    }
    if (%players > 1 && %registeredPlayers > 1)
    {
        rankServer.postMatch(getFileCRC($Game::missionFileName), $platform, %duration, $Game::totalRounds, %players, %scores, "postMatchResponse();");
    }
    else
    {
        echo("Match results not posted: " @ %registeredPlayers @ " of " @ %players @ " players have an account (a ranked match needs two; a player who joined without the master vouching for them is a guest).");
    }
}

function GameConnection::startMission(%this)
{
    commandToClient(%this, 'setWaterState', 0);
    if ($Server::MissionFile $= "fps/data/missions/lobby.mis")
    {
        %this.beginLobby();
    }
    else
    {
        %this.beginRound();
    }
}

function GameConnection::endMission(%this)
{
    if ($Server::MissionFile $= "fps/data/missions/lobby.mis")
    {
        %this.endLobby();
    }
    else
    {
        %this.endRound();
    }
}

function GameConnection::beginLobby(%this)
{
    messageClient(%this, 'MsgClientSetCourse', "", $Game::courseIndex);
    messageClient(%this, 'MsgClientSetNbrRounds', "", $Game::totalRounds);
    messageClient(%this, 'MsgClientSetTimeLimit', "", $Game::timeLimit);
    commandToClient(%this, 'ShowLobby');
    if (%this.newHostName !$= "")
    {
        schedule(3000, 0, messageClient, %this, 'MsgClientHost', %this.newHostName @ " is now the host.");
        %this.newHostName = "";
    }
    if ($Server::PlayerCount + $Server::BotCount > $Pref::Server::MaxPlayers)
    {
        %nbrBotzToRemove = $Server::PlayerCount + $Server::BotCount - $Pref::Server::MaxPlayers;
        for (%i = 0; %i < %nbrBotzToRemove; %i++)
        {
            removeBot();
        }
    }
}

function GameConnection::endLobby(%this)
{
}

function GameConnection::beginRound(%this)
{
    %this.Camera =     new BallCamera()
    {
        dataBlock = Observer;
    };;
    MissionCleanup.add(%this.Camera);
    %this.Camera.scopeToClient(%this);
    %this.setControlObject(%this.Camera);
    $Camera::movementSpeed = 80;
    if (%this.spectator $= "")
    {
        %this.spectator = 1;
    }
    if (%this.spectator)
    {
        %transform = selectStartingLocation();
        %this.Camera.setTransform(%transform);
        %timeLeft = 0;
        if ($Game::startTime > 0)
        {
            %timeLeft = $Game::timeLimit;
            if (%timeLeft != 0)
            {
                %timeLeft -= ($Sim::Time - $Game::startTime) / 60;
            }
        }
        messageClient(%this, 'MsgClientStartSpectating', "", $Game::currentRound, $Game::totalRounds, %timeLeft);
    }
    %this.courseLoaded = 1;
    %numberOfPlayers = 0;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        if (!ClientGroup.getObject(%i).isAIControlled())
        {
            %numberOfPlayers++;
        }
    }
    %loaded = 0;
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        if (ClientGroup.getObject(%i).courseLoaded)
        {
            %loaded++;
        }
    }
    for (%i = 0; %i < ClientGroup.getCount(); %i++)
    {
        if (ClientGroup.getObject(%i).courseLoaded)
        {
            messageClient(ClientGroup.getObject(%i), 'MsgClientWaitingForPlayers', "", %loaded, %numberOfPlayers);
        }
    }
}

function GameConnection::endRound(%this)
{
    %this.courseLoaded = 0;
}

function GameConnection::aimFrom(%this, %position)
{
    if (!%this.isAIControlled())
    {
        %this.Camera.setPosition(%position);
        %this.Camera.setFlyMode();
    }
    else
    {
        %this.aiScheduleNextShot();
    }
    commandToClient(%this, 'aimFrom');
    %this.aiming = 1;
}

function GameConnection::shootBall(%this, %power, %shotVector)
{
    if (%this.freezeFrame)
    {
        return;
    }
    if (!%this.isAIControlled())
    {
        %this.Ball.setTransform(%this.Camera.getTransform());
    }
    if (%this.firstShotOfRound)
    {
        %this.Ball.freeze(0);
        %this.firstShotOfRound = 0;
    }
    if (!%this.isAIControlled())
    {
        %cameraVector = MatrixMulVector(%this.Camera.getEyeTransform(), "0 1 0");
        %initialVelocity = VectorScale(%cameraVector, %power);
    }
    else
    {
        %initialVelocity = %shotVector;
    }
    %this.Ball.setVelocity(%initialVelocity);
    if (%this.activePowerup !$= "")
    {
        %command = %this.activePowerup @ ".shootBall(" @ %this @ ");";
        eval(%command);
    }
    %this.keepTheStreakAlive = 0;
    %this.targetsHit = 0;
    if (!%this.isAIControlled())
    {
        %this.shotOrigin = %this.Camera.getPosition();
    }
    else
    {
        %this.shotOrigin = %this.Ball.getPosition();
    }
    if (%this.Ball.isUnderWater())
    {
        %this.Ball.playAudio(0, shootSubmergedBallAudioProfile);
    }
    else
    {
        if (%power < 40)
        {
            %profile = shootBallSlowAudioProfile;
        }
        else if (%power < 80)
        {
            %profile = shootBallMedAudioProfile;
        }
        else
        {
            %profile = shootBallFastAudioProfile;
        }
        %this.Ball.playAudio(0, %profile);
    }
    if (!%this.isAIControlled())
    {
        %this.switchToFollowCameraSchedule = %this.schedule(100, "switchToFollowCamera");
    }
    else
    {
        %this.switchToFollowCameraSchedule = %this.schedule(1, "switchToFollowCamera");
    }
}

function GameConnection::switchToLandingCamera(%this)
{
    %x = getWord(%this.landingPos, 0);
    %y = getWord(%this.landingPos, 1);
    %z = getWord(%this.landingPos, 2);
    %x += 40;
    %y += 40;
    %z += 40;
    %landingPos = %x @ " " @ %y @ " " @ %z;
    %this.Camera.setTransform(%landingPos);
    %this.Camera.setLookAtMode(%this.Ball);
    commandToClient(%this, 'attachCameraToBall');
}

function GameConnection::kickOutOfAimMode(%this)
{
    if (%this.aiming)
    {
        cancel(%this.switchToFollowCameraSchedule);
        %this.switchToFollowCameraSchedule = %this.schedule(1, "switchToFollowCamera");
    }
}

function GameConnection::switchToFollowCamera(%this)
{
    %this.aiming = 0;
    commandToClient(%this, 'attachCameraToBall');
    if (!%this.isAIControlled())
    {
        %this.Camera.setOrbitMode("0 0 0 1 0 0 0", 1, 12);
    }
}

function GameConnection::ballStopped(%this, %obj)
{
    %stop = 1;
    if (%this.accelerator !$= "" || %this.teleportal !$= "")
    {
        return;
    }
    cancel(%this.switchToFollowCameraSchedule);
    if (!$Game::matchInProgress || !$Game::roundInProgress)
    {
        return;
    }
    if (%this.activePowerup !$= "")
    {
        %command = %this.activePowerup @ ".ballStopped(" @ %this @ ");";
        eval(%command);
    }
    if (!%this.keepTheStreakAlive)
    {
        %this.conTargHit = 0;
        messageClient(%this, 'MsgClientConTargHit', '', %this.conTargHit);
    }
    if (%stop)
    {
        %this.ballStopTime = getSimTime();
        cancel(%this.switchToFollowCameraSchedule);
        %position = %this.Ball.getPosition();
        %this.aimFrom(%this.Ball.getAimFromPosition());
        if ($Game::tutorialMode)
        {
            tutorialBallStopped();
        }
    }
}

function GameConnection::usePowerup(%this)
{
    if (!$Game::roundInProgress)
    {
        return;
    }
    if (%this.storedPowerup $= "")
    {
        return;
    }
    %this.activePowerup = %this.storedPowerup;
    messageClient(%this, 'MsgClientActivatePowerup', 'You activated %1!', %this.activePowerup.name, %this.activePowerup.activateSound);
    %command = %this.storedPowerup @ ".activate(" @ %this @ ");";
    eval(%command);
    %this.storedPowerup = "";
}

function GameConnection::powerupHit(%this, %object)
{
    if (%object.isHidden())
    {
        return;
    }
    if (%object.powerup $= "")
    {
        return;
    }
    %this.keepTheStreakAlive = 1;
    %object.startFade(300, 0, 1);
    %object.schedule(500, hide, 1);
    messageAll('MsgClientPowerupChange', "", "");
    if (%this.activePowerup !$= "")
    {
        %this.powerupDepleted();
    }
    %this.storedPowerup = %object.powerup;
    %object.powerup = "";
    messageClient(%this, 'MsgClientStoredPowerup', '', %this.storedPowerup.bitmap);
    %this.Ball.playAudio(2, powerupAudioProfile);
    if ($Game::tutorialMode)
    {
        tutorialPowerupHit();
    }
    else
    {
        cancel(%object.cyclePowerupTimer);
        %object.cyclePowerupTimer = schedule(20000, 0, spawnPowerup, %object);
    }
}

function GameConnection::powerupDepleted(%this)
{
    if (%this.activePowerup $= "")
    {
        return;
    }
    %command = %this.activePowerup @ ".deactivate(" @ %this @ ");";
    eval(%command);
    %this.activePowerup = "";
    messageClient(%this, 'MsgClientPowerupDepleted', '');
}

function GameConnection::targetHit(%this, %object)
{
    if (isMemberOfGroup(%object, "MissionGroup/teleportals"))
    {
        %this.teleportalHit(%object);
        return;
    }
    if (isMemberOfGroup(%object, "MissionGroup/accelerators"))
    {
        %this.acceleratorHit(%object);
        return;
    }
    if (!$Game::roundInProgress)
    {
        return;
    }
    %object.activateHitEmitter(1);
    if (isMemberOfGroup(%object, "MissionGroup/powerups"))
    {
        %this.powerupHit(%object);
        return;
    }
    %bonusTarget = isMemberOfGroup(%object, "MissionGroup/bonusTargets");
    if (!isMemberOfGroup(%object, "MissionGroup/targets") && !%bonusTarget)
    {
        return;
    }
    if (%object.targetPoints $= "")
    {
        return;
    }
    %originalTargetPoints = %object.targetPoints;
    if (%this.activePowerup !$= "")
    {
        %command = %this.activePowerup @ ".targetHit(" @ %this @ ", " @ %object @ ");";
        eval(%command);
    }
    %targetPoints = %object.targetPoints;
    %object.targetPoints = "";
    %this.keepTheStreakAlive = 1;
    %this.targetsHit++;
    %this.totalTargetsHit++;
    %this.conTargHit++;
    %conTargBonus = (%this.conTargHit - 1) * 25;
    %shotDistance = VectorLen(VectorSub(%object.getPosition(), %this.shotOrigin));
    %shotDistance -= 100;
    if (%shotDistance < 0)
    {
        %shotDistance = 0;
    }
    %distBonus = mFloor(%shotDistance / 50) * 25;
    %multiHitBonus = 0;
    if (%this.targetsHit > 1)
    {
        %multiHitBonus = 150;
    }
    if (isFunction("isCourseRound") && isCourseRound())
    {
        // Courses only (ext/courses.cs): every award shrinks as the round goes on
        %f = courseScoreFactor();
        %targetPoints = mFloor(%targetPoints * %f);
        %conTargBonus = mFloor(%conTargBonus * %f);
        %distBonus = mFloor(%distBonus * %f);
        %multiHitBonus = mFloor(%multiHitBonus * %f);
    }
    %totalPoints = %targetPoints + %conTargBonus + %distBonus + %multiHitBonus;
    %this.score += %totalPoints;
    messageAll('MsgClientScore', '', %this, %this.score, %targetPoints, %conTargBonus, %this.conTargHit, %distBonus, %multiHitBonus);
    messageClient(%this, 'MsgClientConTargHit', '', %this.conTargHit);
    messageClient(%this, '', %totalPoints @ " points scored!");
    %this.Ball.playAudio(2, scoreAudioProfile);
    %object.startFade(300, 0, 1);
    %object.schedule(500, hide, 1);
    if ($Game::tutorialMode)
    {
        tutorialTargetHit();
    }
    if (%bonusTarget)
    {
        %object.nextTargetPoints = %originalTargetPoints;
    }
    else
    {
        $Game::nbrTargets--;
        if ($Game::nbrTargets == 0)
        {
            endRound(0);
        }
    }
    if ($Game::pointLimit != 0 && %this.score >= $Game::pointLimit)
    {
        endRound(0);
    }
}

function GameConnection::teleportalHit(%this, %object)
{
    if (!%this.isAIControlled())
    {
        %this.Camera.setTargetObject(%object);
        %this.Camera.setOrbitMode("0 0 0 1 0 0 0", 1, 30);
    }
    %this.Ball.startFade(500, 0, 1);
    %this.Ball.setTransform(%object.getTransform());
    %this.Ball.freeze(1);
    %object.playAudio(0, teleportalInAudioProfile);
    if ($Game::tutorialMode)
    {
        tutorialTeleportalHit();
    }
    %this.teleportal = %object;
    %this.teleportalSchedule = %this.schedule(1200, teleportalExit, %object);
}

function GameConnection::teleportalExit(%this, %object)
{
    %this.teleportal = "";
    %transform = %object.link.getTransform();
    %rndRot = ((getRandom(30) + 1) / 100) - 0.15;
    %rotMatrix = MatrixCreateFromEuler(0 SPC 0 SPC %rndRot);
    %transform = MatrixMultiply(%transform, %rotMatrix);
    %vec = MatrixMulVector(%transform, "0 1 0");
    %vel = VectorScale(%vec, 35);
    %this.Ball.setTransform(%object.link.getTransform());
    %this.Ball.startFade(1000, 0, 0);
    %this.Ball.freeze(0);
    %this.Ball.setVelocity(%vel);
    if (!%this.isAIControlled())
    {
        %this.Camera.setTargetObject(%this.Ball);
    }
    %object.link.schedule(150, playAudio, 0, teleportalOutAudioProfile);
}

function GameConnection::acceleratorHit(%this, %object)
{
    if (!%this.isAIControlled())
    {
        %this.Camera.setTargetObject(%object);
        %this.Camera.setOrbitMode("0 0 0 1 0 0 0", 1, 30);
    }
    %this.Ball.setTransform(%object.getTransform());
    %this.Ball.freeze(1);
    %object.playAudio(0, teleportalInAudioProfile);
    if ($Game::tutorialMode)
    {
        tutorialAcceleratorHit();
    }
    %this.accelerator = %object;
    %this.acceleratorSchedule = %this.schedule(500, acceleratorExit, %object);
}

function GameConnection::acceleratorExit(%this, %object)
{
    %this.accelerator = "";
    %vec = MatrixMulVector(%object.getTransform(), "0 1 0");
    %vel = VectorScale(%vec, %object.power);
    %this.Ball.freeze(0);
    %this.Ball.setVelocity(%vel);
    if (!%this.isAIControlled())
    {
        %this.Camera.schedule(200, setTargetObject, %this.Ball);
        %this.Camera.schedule(200, setOrbitMode, "0 0 0 1 0 0 0", 1, 12);
    }
    %this.Ball.playAudio(2, acceleratorAudioProfile);
}

function GameConnection::onClientLeaveGame(%this)
{
    %this.powerupDepleted();
    if (isObject(%this.Ball))
    {
        %this.Ball.delete();
    }
    if (isObject(%this.Camera))
    {
        %this.Camera.delete();
    }
    if (%this.isAIControlled())
    {
        return;
    }
    if ($Server::Dedicated && $Server::PlayerCount == 1)
    {
        if ($Game::matchInProgress)
        {
            endRound(1);
            resetMission();
            $Server::MissionFile = "fps/data/missions/lobby.mis";
        }
    }
    else if (%this.isHost)
    {
        %clientIdx = -1;
        %clientIdxWithoutSpectators = -1;
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            %client = ClientGroup.getObject(%i);
            if (%client != %this && !%client.isAIControlled())
            {
                %clientIdx = %i;
            }
            if (%client != %this && !%client.isAIControlled() && !%client.spectator)
            {
                %clientIdxWithoutSpectators = %i;
            }
        }
        if (%clientIdxWithoutSpectators != -1)
        {
            %clientIdx = %clientIdxWithoutSpectators;
        }
        if (%clientIdx == -1)
        {
            warn("Unable to find a new host!");
            return;
        }
        %newHost = ClientGroup.getObject(%clientIdx);
        setHost(%newHost);
        %allSpectators = 1;
        for (%i = 0; %i < ClientGroup.getCount(); %i++)
        {
            if (ClientGroup.getObject(%i) != %this && !ClientGroup.getObject(%i).spectator)
            {
                %allSpectators = 0;
            }
        }
        if (%allSpectators && $Game::matchInProgress)
        {
            endRound(1);
            schedule(0, 0, returnClientsToLobby);
        }
    }
}

function GameConnection::startTeleport(%this)
{
    cancel(%this.acceleratorSchedule);
    cancel(%this.teleportalSchedule);
    %this.accelerator = "";
    %this.teleportal = "";
    %this.powerupDepleted();
    %transform = selectStartingLocation();
    %z = getWord(%transform, 2);
    %z -= 4;
    %ballTransform = setWord(%transform, 2, %z);
    %this.Ball.startFade(500, 0, 1);
    if (%this.aiming)
    {
        commandToClient(%this, 'attachCameraToBall');
    }
    %this.schedule(500, endTeleport, %ballTransform, %transform);
}

function GameConnection::endTeleport(%this, %ballTransform, %transform)
{
    %this.Ball.setTransform(%ballTransform);
    %this.Ball.freeze(0);
    %this.Ball.setVelocity("0 0 0");
    %this.Ball.startFade(1000, 0, 0);
    if (!%this.isAIControlled())
    {
        %this.Camera.setFlyMode();
        %this.Camera.setTransform(%transform);
        %this.Camera.setTargetObject(%this.Ball);
        %this.Camera.setLookAtMode();
    }
    %this.aimFrom(%transform);
}
