datablock CourseTargetData(NormalTargetLow)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/target/startarget.dts";
    skin = "low";
    ambientThread = "ambient";
    emap = "true";
    radarIcon = "fps/client/ui/orbz/radarLowTarget.png";
    hitEmitter = "TargetHit1Emitter";
};

datablock CourseTargetData(NormalTargetMid)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/target/startarget.dts";
    skin = "med";
    ambientThread = "ambient";
    emap = "true";
    radarIcon = "fps/client/ui/orbz/radarMidTarget.png";
    hitEmitter = "TargetHit2Emitter";
};

datablock CourseTargetData(NormalTargetHigh)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/target/startarget.dts";
    skin = "high";
    ambientThread = "ambient";
    emap = "true";
    radarIcon = "fps/client/ui/orbz/radarHighTarget.png";
    hitEmitter = "TargetHit3Emitter";
};

datablock CourseTargetData(BonusTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/target/startarget.dts";
    skin = "bonus";
    ambientThread = "ambient";
    emap = "true";
    radarIcon = "fps/client/ui/orbz/radarBonusTarget.png";
    ambientEmitter = "BonusAmbientEmitter";
    hitEmitter = "TargetHit4Emitter";
};

datablock CourseTargetData(PowerupTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/target/powerup.dts";
    ambientThread = "ambient";
    emap = "true";
    hitEmitter = "TargetHit5Emitter";
};

datablock CourseTargetData(TeleportalTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/objects/teleportal1.dts";
    ambientThread = "ambient";
    emap = "true";
};

datablock CourseTargetData(MagnetAttractTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/objects/mag_att1.dts";
    ambientThread = "ambient";
    emap = "true";
    magnetForce = "40";
};

datablock CourseTargetData(MagnetRepelTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/objects/mag_rep1.dts";
    ambientThread = "ambient";
    emap = "true";
    magnetForce = -40;
};

datablock CourseTargetData(AcceleratorTarget)
{
    category = "CourseTarget";
    shapeFile = "~/data/shapes/objects/accelerator.dts";
    ambientThread = "ambient";
    emap = "true";
};

datablock CourseTargetData(TargetWayPoint)
{
    category = "CourseTarget";
    emap = "true";
};

function isMagnet(%target)
{
    if (%target.getDataBlock().getName() $= "MagnetAttractTarget")
    {
        return 1;
    }
    if (%target.getDataBlock().getName() $= "MagnetRepelTarget")
    {
        return 1;
    }
    return 0;
}
