function serverCmdToggleCamera(%client)
{
    if ($Server::TestCheats || $Server::ServerType $= "SinglePlayer")
    {
        %control = %client.getControlObject();
        if (%control == %client.Player)
        {
            %control = %client.Camera;
            %control.mode = toggleCameraFly;
        }
        else
        {
            %control = %client.Player;
            %control.mode = observerFly;
        }
        %client.setControlObject(%control);
    }
}

function serverCmdDropPlayerAtCamera(%client)
{
    if ($Server::TestCheats)
    {
        if (!%client.Player.isMounted())
        {
            %client.Player.setTransform(%client.Camera.getTransform());
        }
        %client.Player.setVelocity("0 0 0");
        %client.setControlObject(%client.Player);
    }
}

function serverCmdDropCameraAtPlayer(%client)
{
    if ($Server::TestCheats)
    {
        %client.Camera.setTransform(%client.Player.getEyeTransform());
        %client.Camera.setVelocity("0 0 0");
        %client.setControlObject(%client.Camera);
    }
}

function serverCmdSuicide(%client)
{
    if (isObject(%client.Player))
    {
        %client.Player.kill("Suicide");
    }
}

function serverCmdPlayCel(%client, %anim)
{
    if (isObject(%client.Player))
    {
        %client.Player.playCelAnimation(%anim);
    }
}

function serverCmdPlayDeath(%client)
{
    if (isObject(%client.Player))
    {
        %client.Player.playDeathAnimation();
    }
}

function serverCmdSelectObject(%client, %mouseVec, %cameraPoint)
{
    %selectRange = 200;
    %mouseScaled = VectorScale(%mouseVec, %selectRange);
    %rangeEnd = VectorAdd(%cameraPoint, %mouseScaled);
    %searchMasks = (($TypeMasks::PlayerObjectType | $TypeMasks::CorpseObjectType) | $TypeMasks::ItemObjectType) | $TypeMasks::TriggerObjectType;
    %player = %client.Player;
    if ($firstPerson)
    {
        %scanTarg = ContainerRayCast(%cameraPoint, %rangeEnd, %searchMasks, %player);
    }
    else
    {
        %scanTarg = ContainerRayCast(%cameraPoint, %rangeEnd, %searchMasks);
    }
    if (%scanTarg)
    {
        %targetObject = firstWord(%scanTarg);
        %client.setSelectedObj(%targetObject);
    }
}

function serverCmdStartMatch(%client, %fileName, %nbrRounds, %courseImage, %timeLimit)
{
    startMatch(%fileName, %nbrRounds, %courseImage, %timeLimit, 0, 1);
}

function serverCmdReturnToLobby(%client)
{
    endRound(1);
    returnClientsToLobby(%client);
}

function serverCmdSetCourse(%client, %courseIndex)
{
    $Game::courseIndex = %courseIndex;
    $pref::Server::courseIndex = %courseIndex;
    messageAllExcept(%client, -1, 'MsgClientSetCourse', "", %courseIndex);
}

function serverCmdSetNbrRounds(%client, %nbrRounds)
{
    $Game::totalRounds = %nbrRounds;
    messageAllExcept(%client, -1, 'MsgClientSetNbrRounds', "", %nbrRounds);
}

function serverCmdSetTimeLimit(%client, %timeLimit)
{
    $Game::timeLimit = %timeLimit;
    messageAllExcept(%client, -1, 'MsgClientSetTimeLimit', "", %timeLimit);
}

function serverCmdSetOrb(%client, %orbIndex)
{
    %client.orbIndex = %orbIndex;
}

function serverCmdSwitchToObserver(%client)
{
    if (isObject(%client.Ball))
    {
        %client.Ball.delete();
    }
    %client.powerupDepleted();
    %client.storedPowerup = "";
    if (!%client.isHost)
    {
        %client.readyStatus = 0;
        messageAll('MsgClientReadyStatus', "", %client, %client.readyStatus);
    }
    %client.Camera.setFlyMode();
    %client.spectator = 1;
    %rawName = stripChars(detag(getTaggedString(%client.name)), "\x10\x11\x07\x0b\x0c\x0e");
    messageAll('MsgClientSpectator', %rawName @ " has become an observer.", %client, %client.spectator);
    commandToClient(%client, 'setWaterState', 0);
    messageClient(%client, 'MsgClientStartSpectating', "", $Game::currentRound, $Game::totalRounds);
}

function serverCmdTogglePlayerReadyStatus(%client)
{
    %client.readyStatus = !%client.readyStatus;
    messageAll('MsgClientReadyStatus', "", %client, %client.readyStatus);
}

function serverCmdShootBall(%client, %power, %ballSpin)
{
    %client.shootBall(%power, %ballSpin);
}

function serverCmdUsePowerup(%client)
{
    %client.usePowerup();
}

function serverCmdVoiceMessage(%client, %index)
{
    if (%index == -1)
    {
        for (%index = %client.lastVoiceMessage; %index == %client.lastVoiceMessage; %index = getRandom($nbrVoiceMessages - 1))
        {
        }
    }
    serverCmdMessageSent(%client, $voiceMessageText[%index]);
    if (!%client.isSpamming && %client.spamMessageCount < $SPAM_MESSAGE_THRESHOLD)
    {
        messageAll('MsgClientVoiceMessage', "", %index);
        %client.lastVoiceMessage = %index;
    }
}

function testTeleporter(%client)
{
    %client.powerupDepleted();
    %transform = selectStartingLocation();
    %z = getWord(%transform, 2);
    %z -= 4;
    %ballTransform = setWord(%transform, 2, %z);
    %client.Ball.startFade(500, 0, 1);
    if (%client.aiming)
    {
        commandToClient(%client, 'attachCameraToBall');
    }
    messageClient(%client, 'MsgClientGlobalPowerupActivated', '%1 activated %2!', %client.name, TeleporterPowerup.name, "", TeleporterPowerup.globalSound, TeleporterPowerup.globalSoundLoop);
    %client.Ball.schedule(500, setTransform, %ballTransform);
    %client.Ball.schedule(500, setVelocity, "0 0 0");
    %client.Ball.schedule(500, startFade, 1000, 0, 0);
    %client.schedule(500, aimFrom, %transform);
}

function testBuoyant(%client)
{
    if (%client.buoyant $= "")
    {
        %client.buoyant = 0;
    }
    %client.buoyant = !%client.buoyant;
    if (%client.aiming)
    {
        if (%client.Ball !$= "")
        {
            if (%client.Ball.isUnderWater() || %client.Ball.isJustAboveWater())
            {
                %client.switchToFollowCamera();
            }
        }
    }
    %client.Ball.setBuoyant(%client.buoyant);
}

function testFreezeFrame(%client)
{
    if (%client.frozen $= "")
    {
        %client.frozen = 0;
    }
    %client.frozen = !%client.frozen;
    if (%client.aiming)
    {
        if (%client.frozen)
        {
            commandToClient(%client, 'attachCameraToBall');
        }
        else
        {
            commandToClient(%client, 'aimFrom');
        }
    }
    else
    {
        if (%client.frozen)
        {
            %client.oldVelocity = %client.Ball.getVelocity();
        }
        %client.Ball.freeze(%client.frozen);
        if (!%client.frozen)
        {
            %client.Ball.setVelocity(%client.oldVelocity);
        }
    }
    if (%client.frozen)
    {
        messageClient(%client, 'MsgClientGlobalPowerupActivated', "%1 activated %2!", %client.name, FreezeFramePowerup.name, FreezeFramePowerup.globalBitmap, FreezeFramePowerup.globalSound, FreezeFramePowerup.globalSoundLoop);
    }
    else
    {
        messageClient(%client, 'MsgClientGlobalPowerupDeactivated', "Freeze Frame has expired!");
    }
}

function testGoober(%client)
{
    if (%client.goober $= "")
    {
        %client.goober = 0;
    }
    %client.goober = !%client.goober;
    %client.Ball.setHeavy(%client.goober);
    if (%client.goober)
    {
        messageClient(%client, 'MsgClientGlobalPowerupActivated', "%1 activated %2!", %client.name, GooberPowerup.name, GooberPowerup.globalBitmap, GooberPowerup.globalSound, GooberPowerup.globalSoundLoop);
    }
    else
    {
        messageClient(%client, 'MsgClientGlobalPowerupDeactivated', "Curse of the Goober has expired!");
    }
}

function serverCmdKickClient(%client, %kickClient)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (%client == %kickClient)
    {
        return;
    }
    messageClient(%client, 'MsgClientAskKick', "", %kickClient);
}

function serverCmdDoKick(%client, %kickClient)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (%client == %kickClient)
    {
        return;
    }
    kick(%kickClient);
}

function serverCmdDoBan(%client, %kickClient)
{
    if (!%client.isAdmin)
    {
        return;
    }
    if (%client == %kickClient)
    {
        return;
    }
    ban(%kickClient);
}

function serverCmdAddBot(%client)
{
    if (!%client.isHost)
    {
        return;
    }
    addBot();
}

function serverCmdRemoveBot(%client)
{
    if (!%client.isHost)
    {
        return;
    }
    removeBot();
}

function serverCmdStartShootBall(%client)
{
    commandToClient(%client, 'startShootBall');
}

function serverCmdStartPowerMeter(%client)
{
    commandToClient(%client, 'startPowerMeter');
}

function serverCmdRespawn(%client)
{
    if (!%client.Ball.outOfBounds)
    {
        return;
    }
    %client.startTeleport();
}
