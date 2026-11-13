function scoreHud::hide(%this)
{
    %w = getWord(%this.getExtent(), 0);
    %h = getWord(%this.getExtent(), 1);
    %x = getWord(%this.getPosition(), 0);
    %y = 0 - %h;
    %this.resize(%x, %y, %w, %h);
}

function scoreHud::show(%this)
{
    if (%this.score $= "")
    {
        %this.score = 0;
    }
    %this.setText(%this.score);
    %x = getWord(%this.getPosition(), 0);
    %y = 8;
    %this.animatePosition(%x, %y, 0, 250, 0);
}

function scoreHud::setScore(%this, %score, %force)
{
    %this.targetScore = %score;
    if (%force)
    {
        %this.score = %score;
    }
    %this.updateScore();
}

function scoreHud::updateScore(%this)
{
    if (%this.targetScore > %this.score)
    {
        %this.score += 10;
        if (%this.score > %this.targetScore)
        {
            %this.score = %this.targetScore;
        }
    }
    else if (%this.targetScore < %this.score)
    {
        %this.score = %this.targetScore;
    }
    %this.setText(%this.score);
    if (%this.targetScore != %this.score)
    {
        %this.schedule(50, updateScore);
    }
}

function conScoreHud::set(%this, %count)
{
    %childCount = %this.getCount();
    for (%i = 0; %i < %childCount; %i++)
    {
        %ctrl = %this.getObject(0);
        %this.remove(%ctrl);
        %ctrl.delete();
    }
    %row = 0;
    %col = 0;
    for (%i = 0; %i < %count; %i++)
    {
        %image =         new GuiBitmapCtrl()
        {
            profile = "GuiDefaultProfile";
            bitmap = "fps/client/ui/orbz/conTarget.png";
            extent = "20 20";
            position = %col * 20 @ " " @ %row * 20;
        };;
        %col++;
        if (%col == 10)
        {
            %col = 0;
            %row++;
        }
        %this.add(%image);
    }
    if (%count < 10)
    {
        %w = %count * 20;
    }
    else
    {
        %w = 200;
    }
    %h = mCeil(%count / 10) * 20;
    %x = (getWord($pref::Video::resolution, 0) / 2) - (%w / 2);
    %y = getWord(%this.getPosition(), 1);
    %this.resize(%x, %y, %w, %h);
}
