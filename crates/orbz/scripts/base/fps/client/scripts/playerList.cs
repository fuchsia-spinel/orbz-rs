function playerList_add(%id, %name, %rank, %isHost, %isBot, %readyStatus, %spectator, %score, %isLocal)
{
    if ($nbrPlayers $= "")
    {
        $nbrPlayers = 0;
    }
    %i = $nbrPlayers;
    $playerId[%i] = %id;
    $playerName[%i] = %name;
    $playerRank[%i] = %rank;
    $playerIsHost[%i] = %isHost;
    $playerIsBot[%i] = %isBot;
    $playerIsLocal[%i] = %isLocal;
    $playerReadyStatus[%i] = %readyStatus;
    $playerScore[%i] = %score;
    $playerSpectator[%i] = %spectator;
    $nbrPlayers++;
}

function playerList_findById(%id)
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if ($playerId[%i] $= %id)
        {
            return %i;
        }
    }
    return -1;
}

function playerList_remove(%id)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    for (%j = %i; %j < $nbrPlayers - 1; %j++)
    {
        $playerId[%j] = $playerId[%j + 1];
        $playerName[%j] = $playerName[%j + 1];
        $playerRank[%j] = $playerRank[%j + 1];
        $playerIsHost[%j] = $playerIsHost[%j + 1];
        $playerIsBot[%j] = $playerIsBot[%j + 1];
        $playerIsLocal[%j] = $playerIsLocal[%j + 1];
        $playerReadyStatus[%j] = $playerReadyStatus[%j + 1];
        $playerScore[%j] = $playerScore[%j + 1];
        $playerSpectator[%j] = $playerSpectator[%j + 1];
    }
    $nbrPlayers--;
}

function playerList_setReadyStatus(%id, %readyStatus)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    $playerReadyStatus[%i] = %readyStatus;
}

function playerList_setScore(%id, %score)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    $playerScore[%i] = %score;
}

function playerList_setRank(%id, %rank)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    $playerRank[%i] = %rank;
}

function playerList_setHost(%id)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    $playerIsHost[%i] = 1;
    for (%j = 0; %j < $nbrPlayers; %j++)
    {
        if (%j != %i)
        {
            $playerIsHost[%j] = 0;
        }
    }
}

function playerList_setSpectator(%id, %spectator)
{
    %i = playerList_findById(%id);
    if (%i == -1)
    {
        return;
    }
    $playerSpectator[%i] = %spectator;
}

function playerList_clear()
{
    $nbrPlayers = 0;
}

function playerList_isLocalPlayerTheHost()
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if ($playerIsLocal[%i] && $playerIsHost[%i])
        {
            return 1;
        }
    }
    return 0;
}

function playerList_isLocalPlayerSpectator()
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if ($playerIsLocal[%i] && $playerSpectator[%i])
        {
            return 1;
        }
    }
    return 0;
}

function playerList_spectatorCount()
{
    %count = 0;
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if ($playerSpectator[%i])
        {
            %count++;
        }
    }
    return %count;
}

function playerList_areAllPlayersReady()
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if (!$playerReadyStatus[%i] && !$playerHost[%i])
        {
            return 0;
        }
    }
    return 1;
}

function playerList_snapshot()
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        $playerSnapshotName[%i] = $playerName[%i];
        $playerSnapshotScore[%i] = $playerScore[%i];
        $playerSnapshotIsLocal[%i] = $playerIsLocal[%i];
        $playerSnapshotId[%i] = $playerId[%i];
        $playerSnapshotSpectator[%i] = $playerSpectator[%i];
        $playerSnapshotScoreSortIdx[%i] = $playerScoreSortIdx[%i];
    }
}
