function showToolTip(%tipText)
{
    %tipCtrl = getActiveTipCtrl();
    if (isObject(%tipCtrl))
    {
        %tipCtrl.setVisible(1);
        %tipCtrl.setText(%tipText);
    }
}

function hideToolTip()
{
    %tipCtrl = getActiveTipCtrl();
    if (isObject(%tipCtrl))
    {
        %tipCtrl.setVisible(0);
    }
}

function getActiveTipCtrl()
{
    if (Canvas.getContent() == mainMenuGui.getId())
    {
        return mainMenuTipText;
    }
    else if (Canvas.getContent() == lobbyGui.getId())
    {
        return lobbyTipText;
    }
    else if (Canvas.getContent() == playGui.getId())
    {
        return playTipText;
    }
}

function GuiAnimatedButtonCtrl::onMouseEnter(%this)
{
    if ($pref::Game::toolTips)
    {
        if (%this.tip !$= "")
        {
            if (!mainMenuDlg.sleeping)
            {
                showToolTip(%this.tip);
            }
        }
    }
}

function GuiAnimatedButtonCtrl::onMouseLeave(%this)
{
    hideToolTip();
}
