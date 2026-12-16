export class FrameUpdatePatch {
    public id?: number;
    public inlineSession?: string;
    public inputPassthrough?: boolean;
    public parentFrame?: number;
    public zIndex?: number;
    public sizeX?: number;
    public sizeY?: number;
    public transform?: number[];
    public transformScroller?: number | null;
    public clipContent?: boolean;
    public borderRadius?: number;
    public clipPath?: string;
    public clipIsRect?: boolean;
    public opacity?: number;
    public presentedBounds?: number[];
    public presentedClipBounds?: number[];

    fromPatch(jsonMessage: any) {
        if(jsonMessage != null) {
            this.id = jsonMessage["id"];
            this.inlineSession = jsonMessage["inline_session"];
            this.inputPassthrough = jsonMessage["input_passthrough"];
            this.parentFrame = jsonMessage["parent_frame"];
            this.zIndex = jsonMessage["z_index"];
            this.sizeX = jsonMessage["size_x"];
            this.sizeY = jsonMessage["size_y"];
            this.transform = jsonMessage["transform"];
            this.transformScroller = jsonMessage["transform_scroller"];
            this.clipContent = jsonMessage["clip_content"];
            this.borderRadius = jsonMessage["corner_radius"];
            this.clipPath = jsonMessage["clip_path"];
            this.clipIsRect = jsonMessage["clip_is_rect"];
            this.opacity = jsonMessage["opacity"];
            this.presentedBounds = jsonMessage["presented_bounds"];
            this.presentedClipBounds = jsonMessage["presented_clip_bounds"];
        }
    }

    cleanUp(){
        this.id = undefined;
        this.inlineSession = undefined;
        this.inputPassthrough = undefined;
        this.parentFrame = undefined;
        this.zIndex = undefined;
        this.sizeX = 0;
        this.sizeY = 0;
        this.transform = [];
        this.transformScroller = undefined;
        this.clipContent = undefined;
        this.borderRadius = undefined;
        this.clipPath = undefined;
        this.clipIsRect = undefined;
        this.opacity = undefined;
        this.presentedBounds = undefined;
        this.presentedClipBounds = undefined;
    }
}
