function loadMainMenu(%unused)
{
    disconnect();
    mainMenuGui.show();
}

function loadLobby()
{
    loadingGui.setBackgroundBitmap(mainMenuBackground.bitmap);
    loadingGui.fadeIn = 0;
    loadingGui.skipPhase2 = 1;
    loadingGui.show("Loading Lobby", 1);
    schedule(500, 0, "loadLobby2");
}

function loadLobby2()
{
    disconnect();
    createServer("Multiplayer", "fps/data/missions/lobby.mis");
    localConnect($pref::Player::Name, $rankServerId, $playerRank);
}

function loadCourse(%courseIdx, %nbrRounds, %timeLimit)
{
    loadingGui.setBackgroundBitmap($Client::course[%courseIdx].image, 0);
    commandToServer('StartMatch', $Client::course[%courseIdx].fileName, %nbrRounds, $Client::course[%courseIdx].image, %timeLimit);
}

function connectToLobby(%address, %password, %status)
{
    loadingGui.fadeIn = 0;
    loadingGui.setBackgroundBitmap(mainMenuBackground.bitmap);
    loadingGui.backCommand = backToMainMenu;
    %title = "Joining Lobby";
    if (%status $= "Lobby")
    {
        loadingGui.skipPhase2 = 1;
    }
    else if (%status $= "In Progress")
    {
        %title = "Loading Course";
    }
    loadingGui.show(%title, 1);
    schedule(350, 0, connectToLobby2, %address, %password);
}

function connectToLobby2(%address, %password)
{
    disconnect();
    connect(%address, %password, $pref::Player::Name, $rankServerId, $playerRank);
}

function backToMainMenu()
{
    disconnect();
    schedule(350, 0, loadMainMenu);
}

function backToLobby()
{
    loadingGui.fadeOut = 0;
    lobbyGui.fadeIn = 0;
    loadingGui.show("Loading Lobby", 0);
    schedule(250, 0, commandToServer, 'returnToLobby');
}

function showBackButton(%ctrl)
{
    %w = getWord(%ctrl.getExtent(), 0);
    %h = getWord(%ctrl.getExtent(), 1);
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %ctrl.resize(0 - %w, %y, %w, %h);
    %ctrl.animatePosition(5, %y, 0, $pref::Interface::dialogFadeTime, 0);
}

function showNextButton(%ctrl)
{
    %w = getWord(%ctrl.getExtent(), 0);
    %h = getWord(%ctrl.getExtent(), 1);
    %x = getWord($pref::Video::resolution, 0) - %w - 5;
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %ctrl.resize(getWord($pref::Video::resolution, 0), %y, %w, %h);
    %ctrl.animatePosition(%x, %y, 0, $pref::Interface::dialogFadeTime, 0);
}

function hideBackButton(%ctrl)
{
    %w = getWord(%ctrl.getExtent(), 0);
    %h = getWord(%ctrl.getExtent(), 1);
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %ctrl.animatePosition(0 - %w, %y, 0, $pref::Interface::dialogFadeTime, 0);
}

function hideNextButton(%ctrl)
{
    %w = getWord(%ctrl.getExtent(), 0);
    %h = getWord(%ctrl.getExtent(), 1);
    %y = getWord($pref::Video::resolution, 1) - %h - 5;
    %ctrl.animatePosition(getWord($pref::Video::resolution, 0), %y, 0, $pref::Interface::dialogFadeTime, 0);
}
