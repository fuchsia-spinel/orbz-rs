function onMissionDownloadPhase1(%missionName, %unused)
{
    alxSetChannelVolume($SimAudioType, 0);
    $Client::missionName = %missionName;
    if (loadingGui.skipPhase1 $= "")
    {
        loadingGui.skipPhase1 = 0;
    }
    if (loadingGui.skipPhase2 $= "")
    {
        loadingGui.skipPhase2 = 0;
    }
    loadingGui.setProgress(0);
}

function onPhase1Progress(%progress)
{
    if (loadingGui.skipPhase1)
    {
        return;
    }
    if (loadingGui.skipPhase2)
    {
        %newProgress = %progress;
    }
    else
    {
        %newProgress = %progress / 2;
    }
    loadingGui.setProgress(%newProgress);
    Canvas.repaint();
}

function onPhase1Complete()
{
}

function onMissionDownloadPhase2()
{
}

function onPhase2Progress(%progress)
{
    if (loadingGui.skipPhase2)
    {
        return;
    }
    if (loadingGui.skipPhase1)
    {
        %newProgress = %progress;
    }
    else
    {
        %newProgress = (%progress / 2) + 0.5;
    }
    loadingGui.setProgress(%newProgress);
    Canvas.repaint();
}

function onPhase2Complete()
{
    loadingGui.setProgress(1);
}

function onMissionDownloadPhase3()
{
    loadingGui.setProgress(0);
    Canvas.repaint();
}

function onPhase3Progress(%progress)
{
    if (%progress > loadingGui.getProgress())
    {
        loadingGui.setProgress(%progress);
    }
}

function onPhase3Complete()
{
    loadingGui.skipPhase1 = 0;
    loadingGui.skipPhase2 = 0;
    loadingGui.setProgress(1);
    $lightingMission = 0;
}

function onMissionDownloadComplete()
{
}

function switchToLobby()
{
    Canvas.setContent(lobbyGui);
}

function waitingForOtherPlayers()
{
    loadingGui.setMode(3);
}

addMessageCallback('MsgLoadInfo', handleLoadInfoMessage);
addMessageCallback('MsgLoadDescripition', handleLoadDescriptionMessage);
addMessageCallback('MsgLoadInfoDone', handleLoadInfoDoneMessage);

function handleLoadInfoMessage(%unused0, %unused1, %unused2)
{
}

function handleLoadDescriptionMessage(%unused0, %unused1, %line)
{
    loadingGui.qLine[loadingGui.qLineCount] = %line;
    loadingGui.qLineCount++;
    %text = "<spush><font:Arial:16>";
    for (%line = 0; %line < loadingGui.qLineCount - 1; %line++)
    {
        %text = %text @ loadingGui.qLine[%line] @ " ";
    }
    %text = %text @ loadingGui.qLine[%line] @ "<spop>";
}

function handleLoadInfoDoneMessage(%unused0, %unused1)
{
}
