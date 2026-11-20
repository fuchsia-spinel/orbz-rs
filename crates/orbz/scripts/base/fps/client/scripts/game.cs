addMessageCallback('MsgClientJoin', clientJoin);
addMessageCallback('MsgClientDrop', clientDrop);
addMessageCallback('MsgClientReadyStatus', clientReadyStatus);
addMessageCallback('MsgClientSpectator', clientSpectator);
addMessageCallback('MsgClientLoadingCourse', clientLoadingCourse);
addMessageCallback('MsgClientStartRound', clientStartRound);
addMessageCallback('MsgClientStartSpectating', clientStartSpectating);
addMessageCallback('MsgClientCountdown', clientCountdown);
addMessageCallback('MsgClientScore', clientScore);
addMessageCallback('MsgClientRank', clientRank);
addMessageCallback('MsgClientConTargHit', clientConTargHit);
addMessageCallback('MsgClientActivatePowerup', clientActivatePowerup);
addMessageCallback('MsgClientStoredPowerup', clientStoredPowerup);
addMessageCallback('MsgClientPowerupDepleted', clientPowerupDepleted);
addMessageCallback('MsgClientGlobalPowerupActivated', clientGlobalPowerupActivated);
addMessageCallback('MsgClientGlobalPowerupDeactivated', clientGlobalPowerupDeactivated);
addMessageCallback('MsgClientPowerupChange', clientPowerupChange);
addMessageCallback('MsgClientReturningToLobby', clientReturningToLobby);
addMessageCallback('MsgClientReturningToMainMenu', clientReturningToMainMenu);
addMessageCallback('MsgClientMatchOver', clientMatchOver);
addMessageCallback('MsgClientRoundComplete', clientRoundComplete);
addMessageCallback('MsgClientVoiceMessage', clientVoiceMessage);
addMessageCallback('MsgClientEndRoundWarning', clientEndRoundWarning);
addMessageCallback('MsgClientWaitingForPlayers', clientWaitingForPlayers);
addMessageCallback('MsgClientHost', clientHost);
addMessageCallback('MsgClientSetTipText', clientSetTipText);
addMessageCallback('MsgClientRestartMatch', clientRestartMatch);

function clientJoin(%unused0, %unused1, %clientName, %clientRank, %clientId, %guid, %isHost, %isBot, %readyStatus, %spectator, %score, %isLocal)
{
    %newName = stripChars(detag(%clientName), "\x10\x11\x07\x0b\x0c\x0e");
    playerList_add(%clientId, %newName, %clientRank, %isHost, %isBot, %readyStatus, %spectator, %score, %isLocal);
    scoreBoardHud.update();
    lobbyGui.clientJoin(%clientName, %clientRank, %clientId, %guid, %isHost, %isBot, %readyStatus, %score, %isLocal);
}

function clientDrop(%unused0, %unused1, %clientName, %clientId)
{
    playerList_remove(%clientId);
    scoreBoardHud.update();
    lobbyGui.clientDrop();
}

function clientReadyStatus(%unused0, %unused1, %clientId, %readyStatus)
{
    playerList_setReadyStatus(%clientId, %readyStatus);
    scoreBoardHud.update();
    lobbyPlayerList.updateReadyStatus(%clientId);
}

function clientLoadingCourse(%unused0, %unused1, %courseImage, %currentRound, %spectator, %singlePlayer, %tutorialMode)
{
    $Client::singlePlayer = %singlePlayer;
    $Client::tutorialMode = %tutorialMode;
    if (%tutorialMode)
    {
        loadingGui.startMessage = "Starting Tutorial...";
    }
    else if (%singlePlayer)
    {
        loadingGui.startMessage = "Starting Challenge #" @ $Client::challenge + 1 @ "...";
    }
    else if (%spectator)
    {
        loadingGui.startMessage = "Starting Observer...";
    }
    else
    {
        loadingGui.startMessage = "Starting Round #" @ %currentRound @ "...";
    }
    if (%courseImage !$= "")
    {
        loadingGui.setBackgroundBitmap(%courseImage, 0);
    }
    loadingGui.skipPhase1 = !%singlePlayer;
    loadingGui.fadeIn = %singlePlayer;
    loadingGui.show("Loading Course", 1);
}

function clientStartRound(%unused0, %unused1, %currentRound, %totalRounds, %timeLimit, %restart)
{
    $Client::roundStarted = 1;
    scoreBoardCurrentRound.setText("Round " @ %currentRound @ " of " @ %totalRounds);
    if (isTrackPlaying("MenuMusic"))
    {
        fadeMusic();
    }
    playGui.timeLimit = %timeLimit;
    playGui.playCountdown = !$Client::tutorialMode;
    if (!%restart)
    {
        Canvas.getContent().hide();
    }
    playGui.schedule(600, show);
    if ($Client::tutorialMode)
    {
        startTutorial();
    }
    setSpectatorMode(0);
}

function clientStartSpectating(%unused0, %unused1, %currentRound, %totalRounds, %timeLimit)
{
    $Client::singlePlayer = 0;
    $Client::tutorialMode = 0;
    if (%timeLimit !$= "")
    {
        playGui.setTimeLimit(%timeLimit);
    }
    if (Canvas.getContent() != playGui.getId())
    {
        scoreBoardCurrentRound.setText("Round " @ %currentRound @ " of " @ %totalRounds);
        if (isTrackPlaying("MenuMusic"))
        {
            fadeMusic();
        }
        Canvas.getContent().hide();
        playGui.schedule(600, show);
    }
    else
    {
        playGui.showControls();
    }
    setSpectatorMode(1);
}

function clientCountdown(%unused0, %unused1, %start)
{
    if (%start)
    {
        playGui.startCountdown();
    }
    else
    {
        playGui.finishCountdown();
    }
}

function clientScore(%unused0, %unused1, %clientId, %score, %targetPoints, %conTargBonus, %conTargHit, %distBonus, %multiHitBonus)
{
    playerList_setScore(%clientId, %score);
    %i = playerList_findById(%clientId);
    if ($playerIsLocal[%i])
    {
        scoreHud.setScore(%score);
        scoreDetailHud.set(%score, %targetPoints, %conTargBonus, %conTargHit, %distBonus, %multiHitBonus);
    }
    scoreBoardHud.update();
}

function clientHost(%unused0, %unused1, %clientId)
{
    if (%clientId $= "")
    {
        return;
    }
    playerList_setHost(%clientId);
    lobbyPlayerList.update();
    if (Canvas.getContent() == lobbyGui.getId())
    {
        lobbyGui.setHost(playerList_isLocalPlayerTheHost());
    }
}

function clientRank(%unused0, %unused1, %clientId, %rank)
{
    playerList_setRank(%clientId, %rank);
    lobbyPlayerList.update();
}

function clientSpectator(%unused0, %unused1, %clientId, %spectator)
{
    playerList_setSpectator(%clientId, %spectator);
    scoreBoardHud.update();
}

function clientConTargHit(%unused0, %unused1, %count)
{
    conScoreHud.set(%count);
}

function clientReturningToLobby()
{
    if (playGuiFader.getAlpha() == 0)
    {
        playGui.hide();
    }
    fadeMusic();
    loadingGui.fadeOut = 0;
    loadingGui.skipLoadingWindow = 1;
    lobbyGui.fadeIn = 0;
    // remembered so that ShowLobby can cancel it: the host is connected in-process, so the lobby can be ready before this fires,
    // and a loading screen shown after that would never be hidden
    cancel(loadingGui.returnShow);
    loadingGui.returnShow = loadingGui.schedule($pref::Interface::fadeTime + 300, show, "Loading Lobby", 0);
}

function clientReturningToMainMenu()
{
    if (playGuiFader.getAlpha() == 0)
    {
        playGui.hide();
    }
    fadeMusic();
    if (!isDemoPlaying())
    {
        schedule($pref::Interface::fadeTime, 0, loadMainMenu);
    }
}

function clientActivatePowerup(%unused0, %unused1, %unused2, %activateSound)
{
    powerupHud.play();
    gameTipsHud.hide(1);
    if (%activateSound !$= "")
    {
        alxPlay(%activateSound, 0, 0, 0);
    }
}

function clientStoredPowerup(%unused0, %unused1, %bitmap)
{
    powerupHud.show(%bitmap);
    gameTipsHud.showPowerup(%bitmap);
}

function clientPowerupDepleted(%unused0, %unused1)
{
    powerupHud.hide();
}

function clientGlobalPowerupActivated(%unused0, %unused1, %clientName, %unused3, %bitmap, %sound)
{
    if (%bitmap !$= "")
    {
        globalPowerupHud.show(%bitmap);
    }
    $GlobalPowerupSoundHandle = alxPlay(%sound);
}

function clientGlobalPowerupDeactivated(%unused0, %unused1)
{
    globalPowerupHud.hide();
    if (alxIsPlaying($GlobalPowerupSoundHandle))
    {
        alxStop($GlobalPowerupSoundHandle);
    }
}

function clientPowerupChange(%unused0, %unused1, %unused2)
{
}

function clientMatchOver(%unused0, %unused1, %matchAborted)
{
    $Client::roundStarted = 0;
    if (!%matchAborted)
    {
        if ($Client::singlePlayer)
        {
            $pref::matchCountSolo++;
        }
        else
        {
            $pref::matchCountOnline++;
        }
        alxPlay(endRoundAudioProfile, 0, 0, 0);
        playGui.matchOver();
        fadeMusic();
        clientReportScores();
    }
}

// Tell the rank server what scores this game showed at the end of the match, so that it can check them against the result the
// host posts: a host cannot post other scores than its players saw without being found out. Not for solo play, not for the host
// itself (it posts the result), and not when a bot played (the match is not ranked).
function clientReportScores()
{
    if ($Client::singlePlayer || $rankServerId <= 0 || $nbrPlayers < 2)
    {
        return;
    }
    %scores = "";
    %count = 0;
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if ($playerIsLocal[%i] && $playerIsHost[%i])
        {
            return;
        }
        if ($playerIsBot[%i])
        {
            return;
        }
        if (!$playerSpectator[%i])
        {
            if (%count > 0)
            {
                %scores = %scores @ "^";
            }
            %scores = %scores @ $playerName[%i] @ "^" @ $playerScore[%i];
            %count++;
        }
    }
    if (%count > 1)
    {
        rankServer.postWitness(%count, %scores, "witnessResponse();");
    }
}

function clientRoundComplete(%unused0, %unused1)
{
    if (Canvas.getContent() == playGui.getId())
    {
        alxPlay(endRoundAudioProfile, 0, 0, 0);
    }
    $Client::roundStarted = 0;
    playGui.roundComplete();
}

function clientRestartMatch(%unused0, %unused1)
{
    playGui.hideControls();
}

function clientVoiceMessage(%unused0, %unused1, %index)
{
    if (!$pref::Audio::voiceMessages)
    {
        return;
    }
    if (alxIsPlaying($voiceMessageHandle))
    {
        return;
    }
    $voiceMessageHandle = alxPlay("voiceAudioProfile" @ %index, 0, 0, 0);
}

function clientEndRoundWarning(%unused0, %unused1)
{
    clockCtrl.setTime(10);
    playGui.tickCount = 0;
    playGui.playTickSound();
}

function clientWaitingForPlayers(%unused0, %unused1, %loadedPlayers, %totalPlayers)
{
    loadingGui.setWaiting(%loadedPlayers, %totalPlayers);
}

function onServerMessage(%message)
{
    if (%message $= "")
    {
        return;
    }
    if ($pref::Game::parentalFilter)
    {
        if (strpos(%message, "joined the game") != 0 || strpos(%message, "has left the game") != 0 || strpos(%message, "activated") != 0)
        {
            return;
        }
    }
    HudMessageVector.pushBackLine(%message, 0);
    messagesHud.addMessage(%message);
    lobbyMessages.addMessage(%message);
}

function onChatMessage(%message, %unused1, %unused2)
{
    if (%message $= "" || $pref::Game::parentalFilter)
    {
        return;
    }
    HudMessageVector.pushBackLine(%message, 0);
    messagesHud.addMessage(%message);
    lobbyMessages.addMessage(%message);
}

function clientCmdSetWaterState(%inWater)
{
    if (%inWater)
    {
        $UnderWaterSoundHandle = alxPlay(underWaterAudioProfile, 0, 0, 0);
    }
    else
    {
        alxStop($UnderWaterSoundHandle);
    }
}

function setSpectatorMode(%on)
{
    if (%on)
    {
        $Client::isSpectating = 1;
    }
    else
    {
        $Client::isSpectating = 0;
    }
}

$GameDeactivateOpenALDriver = 0;

function onGameDeactivate()
{
    alxListenerf(AL_GAIN_LINEAR, 0);
    alxStopAll();
}

function onGameReactivate()
{
    alxListenerf(AL_GAIN_LINEAR, $pref::Audio::masterVolume);
    alxSetChannelVolume($MusicAudioType, adjustChannelVolume($pref::Audio::channelVolume[$MusicAudioType]));
    alxSetChannelVolume($SimAudioType, adjustChannelVolume($pref::Audio::channelVolume[$SimAudioType]));
    alxSetChannelVolume($GuiAudioType, adjustChannelVolume($pref::Audio::channelVolume[$GuiAudioType]));
    alxSetChannelVolume($VoiceAudioType, adjustChannelVolume($pref::Audio::channelVolume[$VoiceAudioType]));
    %track = $musicTrack;
    $musicTrack = "";
    startMusic(%track);
}

function altEnterToggleFullScreen()
{
    onGameDeactivate();
    $pref::Video::fullScreen = !$pref::Video::fullScreen;
    %x = getWord($pref::Video::resolution, 0);
    %y = getWord($pref::Video::resolution, 1);
    %c = getWord($pref::Video::resolution, 2);
    setScreenMode(%x, %y, %c, $pref::Video::fullScreen);
    onGameReactivate();
}

function clientSetTipText(%unused0, %unused1, %unused2)
{
}
