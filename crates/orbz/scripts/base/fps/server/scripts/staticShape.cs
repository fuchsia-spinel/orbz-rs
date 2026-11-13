function StaticShapeData::create(%data)
{
    %obj =     new StaticShape()
    {
        dataBlock = %data;
    };;
    return %obj;
}
