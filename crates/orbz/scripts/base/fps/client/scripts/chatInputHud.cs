function chatInputHud::show(%this)
{
    %this.visible = 1;
    chatInputCtrl.makeFirstResponder(1);
}

function chatInputHud::hide(%this)
{
    chatInputCtrl.setText("");
    chatInputCtrl.makeFirstResponder(0);
    %this.visible = 0;
}

function chatInputHud::sendMessage(%this)
{
    %text = trim(chatInputCtrl.getValue());
    if (%text !$= "")
    {
        commandToServer('messageSent', %text);
    }
    %this.hide();
}

function chatInputHud::onEscape(%this)
{
    %this.hide();
}
