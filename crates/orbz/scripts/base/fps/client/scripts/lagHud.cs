function lagHud::show(%this)
{
    %this.visible = 1;
    %this.setAlpha(0);
    %this.animateAlpha(1, 0, 250);
}

function lagHud::hide(%this)
{
    %this.visible = 0;
}
