$ScoreBoardHud::topGap = 10;
$ScoreBoardHud::bottomGap = 30;
$ScoreBoardHud::rowHeight = 20;
$ScoreBoardHud::playersShown = 6;

function scoreBoardHud::clearChildren(%this)
{
    %count = scoreBoardHud.getCount();
    for (%i = 2; %i < %count; %i++)
    {
        %ctrl = scoreBoardHud.getObject(2);
        scoreBoardHud.remove(%ctrl);
        %ctrl.delete();
    }
}

function scoreBoardHud::buildChild(%this, %place, %y, %playerIdx)
{
    %placeMarker =     new GuiBitmapCtrl()
    {
        profile = "GuiDefaultProfile";
        bitmap = "fps/client/ui/orbz/placeMarker.png";
        extent = "21 16";
        position = "10 " @ %y + 3;
    };;
    %placeText =     new GuiTextCtrl()
    {
        profile = "scoreBoardPlaceTextProfile";
        extent = "20 15";
        position = "11 " @ %y + 3;
        text = %place;
    };;
    %nameProfile = scoreBoardPlayerNameProfile;
    %scoreProfile = scoreBoardScoreProfile;
    %nameText = "";
    %scoreText = "";
    if (%playerIdx !$= "")
    {
        %nameProfile = $playerIsLocal[%playerIdx] ? "scoreBoardLocalPlayerNameProfile" : "scoreBoardPlayerNameProfile";
        %scoreProfile = $playerIsLocal[%playerIdx] ? "scoreBoardLocalScoreProfile" : "scoreBoardScoreProfile";
        %scoreText = $playerScore[%playerIdx];
        if ($pref::Game::parentalFilter && !$playerIsLocal[%playerIdx])
        {
            %nameText = "Player " @ %playerIdx + 1;
        }
        else
        {
            %nameText = $playerName[%playerIdx];
        }
    }
    %playerName =     new GuiTextCtrl()
    {
        profile = %nameProfile;
        extent = "70 20";
        position = "35 " @ %y;
        text = %nameText;
    };;
    %score =     new GuiTextCtrl()
    {
        profile = %scoreProfile;
        hAlign = "right";
        hAlignPadding = "10";
        extent = "50 20";
        position = "100 " @ %y;
        text = %scoreText;
    };;
    %this.add(%placeMarker);
    %this.add(%placeText);
    %this.add(%playerName);
    %this.add(%score);
}

function scoreBoardHud::buildChildren(%this)
{
    %this.clearChildren();
    %y = $ScoreBoardHud::topGap;
    %place = 1;
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        if (!$playerSpectator[$playerScoreSortIdx[%i]])
        {
            %this.buildChild(%place, %y, $playerScoreSortIdx[%i]);
            %y += $ScoreBoardHud::rowHeight;
            %place++;
        }
    }
    for (%i = %place; %i <= $ScoreBoardHud::playersShown; %i++)
    {
        %this.buildChild(%place, %y);
        %y += $ScoreBoardHud::rowHeight;
        %place++;
    }
    %this.childrenCreated = 1;
}

function scoreBoardHud::update(%this)
{
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        %tempScore[%i] = $playerScore[%i];
    }
    for (%i = 0; %i < $nbrPlayers; %i++)
    {
        %temp = -1;
        %idx = -1;
        for (%j = 0; %j < $nbrPlayers; %j++)
        {
            if (%tempScore[%j] > %temp)
            {
                %temp = %tempScore[%j];
                %idx = %j;
            }
        }
        $playerScoreSortIdx[%i] = %idx;
        %tempScore[%idx] = -1;
    }
    %this.setState(%this.state);
}

function scoreBoardHud::toggle(%this)
{
    %newState = %this.state + 1;
    if (%newState > 2)
    {
        %newState = 0;
    }
    %this.setState(%newState);
}

function scoreBoardHud::setState(%this, %state, %dontAnimate)
{
    %x = getWord(%this.getPosition(), 0);
    %y = getWord(%this.getPosition(), 1);
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    if (%state == 0)
    {
        %x = 0 - %w;
    }
    else if (%state == 1)
    {
        $ScoreBoardHud::playersShown = $nbrPlayers - playerList_spectatorCount();
        if ($ScoreBoardHud::playersShown < 6)
        {
            $ScoreBoardHud::playersShown = 6;
        }
        %h = $ScoreBoardHud::topGap + $ScoreBoardHud::bottomGap + ($ScoreBoardHud::rowHeight * $ScoreBoardHud::playersShown);
        %this.resize(%x, %y, %w, %h);
        %x = 5;
    }
    else if (%state == 2)
    {
        if ($nbrPlayers <= 6)
        {
            %this.setState(0);
            return;
        }
        $ScoreBoardHud::playersShown = 6;
        %h = $ScoreBoardHud::topGap + $ScoreBoardHud::bottomGap + ($ScoreBoardHud::rowHeight * $ScoreBoardHud::playersShown);
        %x = 5;
    }
    if (%dontAnimate)
    {
        %this.resize(%x, %y, %w, %h);
    }
    else
    {
        if (%x != getWord(%this.getPosition(), 0) || %y != getWord(%this.getPosition(), 1))
        {
            %this.animatePosition(%x, %y, 0, 0, 1);
        }
        if (%w != getWord(%this.getExtent(), 0) || %h != getWord(%this.getExtent(), 1))
        {
            %this.animateExtent(%w, %h, 0, 0, 1);
        }
    }
    %this.state = %state;
    %this.buildChildren();
}
