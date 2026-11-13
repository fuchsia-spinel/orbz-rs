function recordingsDlg::onWake()
{
    RecordingsDlgList.clear();
    %i = 0;
    %filespec = $currentMod @ "/recordings/*.rec";
    echo(%filespec);
    for (%file = findFirstFile(%filespec); %file !$= ""; %file = findNextFile(%filespec))
    {
        %fileName = fileBase(%file);
        if (strstr(%file, "/CVS/") == -1)
        {
            RecordingsDlgList.addRow(%i++, %fileName);
        }
    }
    RecordingsDlgList.sort(0);
    RecordingsDlgList.setSelectedRow(0);
    RecordingsDlgList.scrollVisible(0);
}

function StartSelectedDemo()
{
    %sel = RecordingsDlgList.getSelectedId();
    %rowText = RecordingsDlgList.getRowTextById(%sel);
    %file = $currentMod @ "/recordings/" @ getField(%rowText, 0) @ ".rec";
    if (playDemo(%file))
    {
        Canvas.popDialog(recordingsDlg);
        ServerConnection.prepDemoPlayback();
    }
    else
    {
        MessageBoxOK("Playback Failed", "Demo playback failed for file '" @ %file @ "'.");
    }
}

function startDemoRecord()
{
    stopRecord();
    if (isDemoPlaying())
    {
        return;
    }
    for (%i = 0; %i < 1000; %i++)
    {
        %num = %i;
        if (%num < 10)
        {
            %num = 0 @ %num;
        }
        if (%num < 100)
        {
            %num = 0 @ %num;
        }
        %file = $currentMod @ "/recordings/demo" @ %num @ ".rec";
        if (!isFile(%file))
        {
            break;
        }
    }
    if (%i == 1000)
    {
        return;
    }
    $DemoFileName = %file;
    ServerConnection.prepDemoRecord();
    startRecord($DemoFileName);
    if (!isDemoRecording())
    {
        deleteFile($DemoFileName);
        error("Failed to record to file [" @ $DemoFileName @ "].");
        $DemoFileName = "";
    }
    else
    {
        echo("Recording to file [" @ $DemoFileName @ "].");
    }
}

new ActionMap(demoPlaybackMap);
demoPlaybackMap.bind(keyboard, escape, stopAutoPlayMode);

function stopDemoRecord()
{
    if (isDemoRecording())
    {
        ChatHud.addLine("\x05Recording file [\x03" @ $DemoFileName @ "\x0f] finished.");
        stopRecord();
    }
}

function buildDemoList()
{
    $numDemoFiles = 0;
    %filespec = "*.rec";
    for (%file = findFirstFile(%filespec); %file !$= ""; %file = findNextFile(%filespec))
    {
        if (strstr(%file, "/CVS/") == -1)
        {
            $demoFiles[$numDemoFiles] = %file;
            $numDemoFiles++;
        }
    }
}

function startDemoPlayback(%file)
{
    disconnect();
    if (playDemo(%file))
    {
        ServerConnection.prepDemoPlayback();
        return 1;
    }
    else
    {
        MessageBoxOK("Playback Failed", "Demo playback failed for file '" @ %file @ "'.");
    }
    return 0;
}

function playNextAutoDemo()
{
    if ($numDemoFiles <= 0)
    {
        warn("Autodemo: no demos available");
        return 0;
    }
    if ($nextDemo $= "")
    {
        $nextDemo = 0;
    }
    else
    {
        $nextDemo++;
    }
    if ($nextDemo >= $numDemoFiles || $nextDemo < 0)
    {
        $nextDemo = 0;
    }
    error("playing demo: " @ $demoFiles[$nextDemo]);
    return startDemoPlayback($demoFiles[$nextDemo]);
}

function startAutoPlayMode()
{
    buildDemoList();
    if (playNextAutoDemo())
    {
        demoPlaybackMap.push();
    }
}

function stopAutoPlayMode(%val)
{
    if (!%val)
    {
        return;
    }
    if ($performanceTest)
    {
        perfTestCancelled();
        return;
    }
    $autoPlayMode = 0;
    disconnect();
    demoPlaybackMap.pop();
    backToMainMenu();
}

function demoPlaybackComplete()
{
    if ($performanceTest)
    {
        perfFilePlaybackComplete();
        return;
    }
    if ($playDemo)
    {
        quit();
        return;
    }
    disconnect();
    if ($autoPlayMode && playNextAutoDemo())
    {
        return;
    }
    demoPlaybackMap.pop();
    backToMainMenu();
}
