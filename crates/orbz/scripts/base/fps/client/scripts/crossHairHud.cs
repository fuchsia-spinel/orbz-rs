function crossHairHud::adjustSize()
{
    %sx = getWord($pref::Video::resolution, 0);
    %sy = getWord($pref::Video::resolution, 1);
    if (%sx == 800)
    {
        %w = 35;
    }
    else if (%sx == 1024)
    {
        %w = 40;
    }
    else if (%sx == 1280)
    {
        %w = 45;
    }
    else if (%sx == 1600)
    {
        %w = 50;
    }
    crossHairHud.resize((%sx / 2) - (%w / 2), (%sy / 2) - (%w / 2), %w, %w);
}

function crossHairHud::init(%this)
{
    %this.index = $pref::Interface::crosshair;
    if (%this.index $= "")
    {
        %this.index = 0;
    }
    %this.update();
}

function crossHairHud::update(%this)
{
    crossHairHud.setBitmap("fps/client/ui/orbz/crosshair" @ %this.index @ ".png");
}

function crossHairHud::next(%this)
{
    %this.index++;
    if (%this.index > 5)
    {
        %this.index = 0;
    }
    $pref::Interface::crosshair = %this.index;
    %this.update();
}
