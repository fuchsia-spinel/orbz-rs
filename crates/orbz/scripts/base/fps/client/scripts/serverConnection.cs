addMessageCallback('MsgConnectionError', handleConnectionErrorMessage);

function handleConnectionErrorMessage(%unused0, %unused1, %msgError)
{
    $ServerConnectionErrorMessage = %msgError;
}

function GameConnection::initialControlSet(%this)
{
    if (Editor::checkActiveLoadDone())
    {
        return;
    }
}

function GameConnection::setLagIcon(%this, %state)
{
    if (%this.getAddress() $= "local")
    {
        return;
    }
    LagIcon.setVisible(%state $= "true");
}

function GameConnection::onConnectionAccepted(%this)
{
    LagIcon.setVisible(0);
}

function GameConnection::onConnectionTimedOut(%this)
{
    disconnectedCleanup();
    showConnectionMessage("The connection to the server\nhas timed out.", "loadMainMenu(true);");
}

function GameConnection::onConnectionDropped(%this, %msg)
{
    disconnectedCleanup();
    if (%msg $= "")
    {
        %msg = "The server has terminated\nthe connection!";
    }
    showConnectionMessage(%msg, "loadMainMenu(true);");
}

function GameConnection::onConnectionError(%this, %msg)
{
    disconnectedCleanup();
    showConnectionMessage($ServerConnectionErrorMessage, "loadMainMenu(true);");
}

function onConnectRequestRejected(%msg)
{
    if (%msg $= "CR_INVALID_PROTOCOL_VERSION")
    {
        %error = "Your game version is not\ncompatible with this server.";
    }
    else if (%msg $= "CR_INVALID_CONNECT_PACKET")
    {
        %error = "Internal Error\nBadly formed network packet.";
    }
    else if (%msg $= "CR_YOUAREBANNED")
    {
        %error = "You are not allowed\nto play on this server.";
    }
    else if (%msg $= "CR_SERVERFULL")
    {
        %error = "This server is full.";
    }
    else
    {
        %error = "Connection error\nCode = " @ %msg;
    }
    disconnectedCleanup();
    showConnectionMessage(%error, "loadMainMenu(true);");
}

function onChallengeRequestRejected(%msg)
{
    CloseMessagePopup();
    disconnectedCleanup();
    if (%msg $= "CHR_PASSWORD")
    {
        if ($Client::Password $= "")
        {
            showConnectionMessage("That server requires\na password.", "loadMainMenu(true);");
        }
        else
        {
            $Client::Password = "";
            showConnectionMessage("That password is incorrect.", "loadMainMenu(true);");
        }
        return;
    }
    else if (%msg $= "CHR_PROTOCOL")
    {
        %error = "Your game version is not\ncompatible with this server.";
    }
    else if (%msg $= "CHR_CLASSCRC")
    {
        %error = "Your game version is not\ncompatible with this server.";
    }
    else if (%msg $= "CHR_INVALID_CHALLENGE_PACKET")
    {
        %error = "Internal Error\nInvalid server response packet.";
    }
    else
    {
        %error = "Connection challenge error\nCode = " @ %msg;
    }
    showConnectionMessage(%error, "loadMainMenu(true);");
}

function onConnectRequestTimedOut()
{
    disconnectedCleanup();
    showConnectionMessage("Your connection to the\nserver has timed out.", "loadMainMenu(true);");
}

function disconnect()
{
    if (isObject(ServerConnection))
    {
        ServerConnection.delete();
    }
    disconnectedCleanup();
    destroyServer();
}

function disconnectedCleanup()
{
    HudMessageVector.clear();
    if (isObject(MusicPlayer))
    {
        MusicPlayer.stop();
    }
    LagIcon.setVisible(0);
    lobbyPlayerList.clear();
    playerList_clear();
    clearTextureHolds();
    purgeResources();
}

function showConnectionMessage(%msg, %command)
{
    Canvas.getContent().hide();
    errorGui.schedule(150, show);
    alertWindow.setText("Alert");
    alertDlg.setMessage(%msg);
    alertDlg.command = %command;
    alertDlg.schedule(300, show);
}
