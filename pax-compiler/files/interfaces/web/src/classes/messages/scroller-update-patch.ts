export class ScrollerUpdatePatch {
    public id?: number;
    public parentFrame?: number;
    public zIndex?: number;
    public sizeX?: number;
    public sizeY?: number;
    public clipContent?: boolean;
    public borderRadius?: number;
    public sizeInnerPaneX? : number;
    public sizeInnerPaneY? : number;
    public snapPointsX?: number[];
    public snapPointsY?: number[];
    public transform? : number[];
    public opacity? : number;
    public scrollX? : number;
    public scrollY? : number;
    public contentOriginX?: number;
    public contentOriginY?: number;
    public autoScrollVelocityX?: number;
    public presentationScrollX?: number;
    public presentationScrollY?: number;
    public scrollRevisionX?: number;
    public scrollRevisionY?: number;
    public contentLayerId? : number;
    public presentationProjection?: number[];
    public presentedBounds? : number[];
    public presentedClipBounds? : number[];

    fromPatch(jsonMessage: any) {
        this.id = jsonMessage["id"];
        this.parentFrame = jsonMessage["parent_frame"];
        this.zIndex = jsonMessage["z_index"];
        this.sizeX = jsonMessage["size_x"];
        this.sizeY = jsonMessage["size_y"];
        this.clipContent = jsonMessage["clip_content"];
        this.borderRadius = jsonMessage["corner_radius"];
        this.sizeInnerPaneX = jsonMessage["size_inner_pane_x"];
        this.sizeInnerPaneY = jsonMessage["size_inner_pane_y"];
        this.snapPointsX = jsonMessage["snap_points_x"];
        this.snapPointsY = jsonMessage["snap_points_y"];
        this.transform = jsonMessage["transform"];
        this.opacity = jsonMessage["opacity"];
        this.scrollX = jsonMessage["scroll_x"];
        this.scrollY = jsonMessage["scroll_y"];
        this.contentOriginX = jsonMessage["content_origin_x"];
        this.contentOriginY = jsonMessage["content_origin_y"];
        this.autoScrollVelocityX = jsonMessage["auto_scroll_velocity_x"];
        this.presentationScrollX = jsonMessage["presentation_scroll_x"];
        this.presentationScrollY = jsonMessage["presentation_scroll_y"];
        this.scrollRevisionX = jsonMessage["scroll_revision_x"];
        this.scrollRevisionY = jsonMessage["scroll_revision_y"];
        this.contentLayerId = jsonMessage["content_layer_id"];
        this.presentationProjection = jsonMessage["presentation_projection"];
        this.presentedBounds = jsonMessage["presented_bounds"];
        this.presentedClipBounds = jsonMessage["presented_clip_bounds"];
    }

    cleanUp(){
        this.id = undefined;
        this.parentFrame = undefined;
        this.zIndex = undefined;
        this.sizeX = 0;
        this.sizeY = 0;
        this.clipContent = undefined;
        this.borderRadius = undefined;
        this.sizeInnerPaneX = 0;
        this.sizeInnerPaneY = 0;
        this.snapPointsX = undefined;
        this.snapPointsY = undefined;
        this.transform = [];
        this.opacity = undefined;
        this.scrollX = 0;
        this.scrollY = 0;
        this.contentOriginX = undefined;
        this.contentOriginY = undefined;
        this.autoScrollVelocityX = undefined;
        this.presentationScrollX = 0;
        this.presentationScrollY = 0;
        this.scrollRevisionX = undefined;
        this.scrollRevisionY = undefined;
        this.contentLayerId = undefined;
        this.presentationProjection = undefined;
        this.presentedBounds = undefined;
        this.presentedClipBounds = undefined;
    }
}
