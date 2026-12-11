export class ScreenshotPatch {
    public id?: number;
    public scale?: number;
    public thumbnail = false;

    fromPatch(jsonMessage: any) {
        this.id = jsonMessage["id"];
        this.scale = jsonMessage["scale"];
        this.thumbnail = jsonMessage["thumbnail"] === true;
    }

    cleanUp(){
        this.id = undefined;
        this.scale = undefined;
        this.thumbnail = false;
    }
}
