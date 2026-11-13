function initClient()
{
    echo("\n--------- Initializing FPS: Client ---------");
    $Server::Dedicated = 0;
    $Client::MissionFileSpec = "*/missions/*.mis";
    $Client::GameTypeQuery = "Orbz";
    $Client::MissionTypeQuery = "Any";
    initBaseClient();
    initCanvas("Orbz");
    exec("./scripts/audioProfiles.cs");
    exec("./scripts/playerList.cs");
    exec("./scripts/courseList.cs");
    exec("./scripts/solo.cs");
    exec("./ui/defaultGameProfiles.cs");
    exec("./ui/PlayGui.gui");
    exec("./ui/mainMenuGui.gui");
    exec("./ui/loadingGui.gui");
    exec("./ui/optionsDlg.gui");
    exec("./ui/quitDlg.gui");
    exec("./ui/lobbyGui.gui");
    exec("./ui/helpDlg.gui");
    exec("./ui/nextRoundDlg.gui");
    exec("./ui/mainMenuDlg.gui");
    exec("./ui/playMenuDlg.gui");
    exec("./ui/loginDlg.gui");
    exec("./ui/soloDlg.gui");
    exec("./ui/searchDlg.gui");
    exec("./ui/hostDlg.gui");
    exec("./ui/serverPasswordDlg.gui");
    exec("./ui/registrationDlg.gui");
    exec("./ui/newPlayerDlg.gui");
    exec("./ui/createAccountDlg.gui");
    exec("./ui/validateAccountDlg.gui");
    exec("./ui/quickPlayDlg.gui");
    exec("./ui/filterDlg.gui");
    exec("./ui/directConnectDlg.gui");
    exec("./ui/questionDlg.gui");
    exec("./ui/alertDlg.gui");
    exec("./ui/finalScoresDlg.gui");
    exec("./ui/lobbyQuitDlg.gui");
    exec("./ui/sendPasswordDlg.gui");
    exec("./ui/errorGui.gui");
    exec("./ui/serverMessageDlg.gui");
    exec("./ui/rankDlg.gui");
    exec("./ui/updateProfileDlg.gui");
    exec("./ui/updatePasswordDlg.gui");
    exec("./ui/updateEmailDlg.gui");
    exec("./ui/audioDlg.gui");
    exec("./ui/videoDlg.gui");
    exec("./ui/controlsDlg.gui");
    exec("./ui/qualityDlg.gui");
    exec("./ui/gameDlg.gui");
    exec("./ui/qualityPresetDlg.gui");
    exec("./ui/parentPasswordDlg.gui");
    exec("./ui/botzDlg.gui");
    exec("./ui/soloOrbDlg.gui");
    exec("./ui/buyNowGui.gui");
    exec("./ui/shockwaveRegDlg.gui");
    exec("./ui/ggRegDlg.gui");
    exec("./ui/freePlayExpiredDlg.gui");
    exec("./ui/maxChallengesDlg.gui");
    exec("./ui/exitGui.gui");
    exec("./scripts/client.cs");
    exec("./scripts/missionDownload.cs");
    exec("./scripts/serverConnection.cs");
    exec("./scripts/game.cs");
    exec("./scripts/golf.cs");
    exec("./scripts/scoreBoardHud.cs");
    exec("./scripts/radarHud.cs");
    exec("./scripts/clockHud.cs");
    exec("./scripts/crossHairHud.cs");
    exec("./scripts/scoreHud.cs");
    exec("./scripts/powerupHud.cs");
    exec("./scripts/messagesHud.cs");
    exec("./scripts/chatInputHud.cs");
    exec("./scripts/scoreDetailHud.cs");
    exec("./scripts/shell.cs");
    exec("./scripts/masterServer.cs");
    exec("./scripts/messageScroll.cs");
    exec("./scripts/gameTips.cs");
    exec("./scripts/toolTips.cs");
    exec("./scripts/perftest.cs");
    exec("./scripts/tutorial.cs");
    exec("./scripts/orbz.cs");
    exec("./scripts/ignition.cs");
    exec("./scripts/default.bind.cs");
    exec("./highScores.cs");
    setNetPort(0);
    setShadowDetailLevel($pref::shadows);
    setDefaultFov($pref::Player::defaultFov);
    setZoomSpeed($pref::Player::zoomSpeed);
    Canvas.setCursor("DefaultCursor");
    if (!isProductRegistered())
    {
        if (isRegistrationSupported())
        {
            if (getPublisherString() $= "GarageGames")
            {
                ggRegDlg.show();
            }
            else if (getPublisherString() $= "TransGaming")
            {
                registrationDlg.show();
            }
            else if (getPublisherString() $= "Shockwave")
            {
                shockwaveRegDlg.show();
            }
            else
            {
                error("Unable to locate registration dialog for " @ getPublisherString());
                quit();
            }
        }
        else if (getPublisherString() $= "RealArcade")
        {
            initMainMenu();
        }
        else if (getPublisherString() $= "dotMac")
        {
            quit();
        }
        else if (getPublisherString() $= "Lindows")
        {
            quit();
        }
        else if (getPublisherString() $= "Softwrap")
        {
            initMainMenu();
        }
        else if (getPublisherString() $= "21-6")
        {
            initMainMenu();
        }
        else
        {
            error("Unable to locate registration dialog for " @ getPublisherString());
            quit();
        }
    }
    else
    {
        initMainMenu();
    }
}

function initMainMenu()
{
    if ($pref::playCount $= "" || $pref::isRegistered !$= isProductRegistered())
    {
        $pref::activated = 0;
        $pref::playCount = 1;
        $pref::playCountOffline = 0;
        $pref::matchCountOnline = 0;
        $pref::matchCountSolo = 0;
        $pref::Player::lastServerMessage = 0;
        $pref::Player::highScoreRefreshDate = "";
    }
    else
    {
        $pref::playCount++;
    }
    $pref::isRegistered = isProductRegistered();
    Canvas.getContent().hide();
    if ($performanceTest)
    {
        startPerformanceTest();
    }
    else if ($playDemo)
    {
        startDemoPlayback("fps/recordings/" @ $playDemoFile);
    }
    else if ($startInLobby)
    {
        loadLobby();
    }
    else
    {
        rankServer.checkVersion(getVersionString(), $platform, $pref::Player::lastServerMessage, $pref::playCount, getPublisherString(), isProductRegistered(), !$pref::activated, $pref::playCountOffline, $pref::matchCountOnline, $pref::matchCountSolo, "mainMenuGui.onCheckVersionResponse();");
        $pref::playCountOffline++;
        loadMainMenu();
    }
}
