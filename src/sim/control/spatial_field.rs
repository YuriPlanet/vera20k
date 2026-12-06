//! AP-014 shared coarse field. Values are potential source counts, not DPS,
//! predicted survival, native firing permission, or a complete path planner.
//! A rectangle update is four corner writes, independent of its area. The
//! result is rebuilt coherently before publication. No enemy source outside
//! the observer's legal contact projection should be supplied.

pub const CHANNELS: usize = 8;
pub const GROUND: usize = 0;
pub const AIR: usize = 1;
pub const SURFACE: usize = 2;
pub const CONTROL: usize = 3;
pub const UNRESOLVED: usize = 4;
pub const FRIENDLY: usize = 5;
pub const OWN_ASSET: usize = 6;
pub const HOSTILE_ASSET: usize = 7;
const MAX_TILES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub extent: (u16, u16),
    pub side: u32,
    pub width: usize,
    pub height: usize,
}

impl Layout {
    pub fn new(extent: (u16, u16)) -> Option<Self> {
        if extent.0 == 0 || extent.1 == 0 { return None; }
        let mut side = 8u32;
        loop {
            let width = u32::from(extent.0).div_ceil(side) as usize;
            let height = u32::from(extent.1).div_ceil(side) as usize;
            if width * height <= MAX_TILES {
                return Some(Self { extent, side, width, height });
            }
            side *= 2;
        }
    }
    pub fn tile(self, cell: (u16,u16)) -> Option<(usize,usize)> {
        if cell.0 >= self.extent.0 || cell.1 >= self.extent.1 { return None; }
        Some(((u32::from(cell.0)/self.side) as usize,(u32::from(cell.1)/self.side) as usize))
    }
    pub fn center(self, x: usize, y: usize) -> (u16,u16) {
        (((x as u32*self.side+self.side/2).min(u32::from(self.extent.0)-1)) as u16,
         ((y as u32*self.side+self.side/2).min(u32::from(self.extent.1)-1)) as u16)
    }
}

pub struct Accumulator {
    layout: Layout,
    delta: Vec<[i64;CHANNELS]>,
}
impl Accumulator {
    pub fn new(layout: Layout) -> Self {
        Self { layout, delta: vec![[0;CHANNELS];(layout.width+1)*(layout.height+1)] }
    }
    /// Intersect the broad reach box with the map. Count the source once in
    /// each touched tile; no falloff or interpolation grants precise safety.
    pub fn add(&mut self, cell:(u16,u16), reach:i32, channel:usize) {
        if channel >= CHANNELS || reach < 0 || self.layout.tile(cell).is_none() { return; }
        let l=self.layout;
        let r=i64::from(reach);
        let axis=|v:u16,extent:u16| {
            let v=i64::from(v); let cap=i64::from(extent)-1;
            (((v-r).max(0)/i64::from(l.side)) as usize,
             ((v+r).min(cap)/i64::from(l.side)) as usize+1)
        };
        let (x0,x1)=axis(cell.0,l.extent.0);
        let (y0,y1)=axis(cell.1,l.extent.1);
        let stride=l.width+1;
        for (x,y,sign) in [(x0,y0,1),(x1,y0,-1),(x0,y1,-1),(x1,y1,1)] {
            self.delta[y*stride+x][channel]+=sign;
        }
    }
    pub fn finish(mut self, tick:u64) -> Field {
        let l=self.layout;
        let stride=l.width+1;
        let mut cells=Vec::with_capacity(l.width*l.height);
        for y in 0..l.height {
            let mut run=[0i64;CHANNELS];
            for x in 0..l.width {
                let idx=y*stride+x;
                let mut value=[0u32;CHANNELS];
                for c in 0..CHANNELS {
                    run[c]+=self.delta[idx][c];
                    let above=if y==0 {0}else{self.delta[(y-1)*stride+x][c]};
                    self.delta[idx][c]=run[c]+above;
                    value[c]=self.delta[idx][c].clamp(0,i64::from(u32::MAX)) as u32;
                }
                cells.push(value);
            }
        }
        Field { layout:l, tick, cells, knowledge:vec![TileKnowledge::Unknown;l.width*l.height] }
    }
}

/// Confidence of the sampled tile center, not all cells in the tile.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum TileKnowledge { Unknown, Explored, Visible }

pub struct Field {
    pub layout: Layout,
    pub tick: u64,
    cells: Vec<[u32;CHANNELS]>,
    knowledge:Vec<TileKnowledge>,
}
impl Field {
    pub fn sample_centers(&mut self, mut known:impl FnMut((u16,u16))->TileKnowledge) {
        let l=self.layout;
        for y in 0..l.height {for x in 0..l.width {
            self.knowledge[y*l.width+x]=known(l.center(x,y));
        }}
    }
    pub fn knowledge_at(&self,cell:(u16,u16))->Option<TileKnowledge>{
        let (x,y)=self.layout.tile(cell)?;
        self.knowledge.get(y*self.layout.width+x).copied()
    }
    /// A zero count is NOT proof of safety, even for a visible center.
    pub fn at(&self, cell:(u16,u16)) -> Option<&[u32;CHANNELS]> {
        let (x,y)=self.layout.tile(cell)?;
        self.cells.get(y*self.layout.width+x)
    }
    pub fn covered_tiles(&self, channel:usize) -> usize {
        if channel>=CHANNELS {return 0;}
        self.cells.iter().filter(|v|v[channel]>0).count()
    }
}

/// Witnessed coarse edges. A missing edge is UNKNOWN/unsampled, not proof
/// of disconnection. Adjacent representatives must have a witnessed local
/// leg; native reachability remains a separate final query.
#[derive(Debug, Default)]
pub struct RegionGraph {
    pub ground: Vec<(usize,usize)>,
    pub water: Vec<(usize,usize)>,
    pub probes: usize,
    pub budget_exhausted: bool,
}
impl RegionGraph {
    pub fn build(layout:Layout, budget:usize,
        mut cell_known:impl FnMut((u16,u16),bool)->bool,
        mut connected:impl FnMut((u16,u16),(u16,u16),bool)->bool) -> Self {
        let mut graph=Self::default();
        'tiles: for y in 0..layout.height {
            for x in 0..layout.width {
                let a=layout.center(x,y);
                for (nx,ny) in [(x+1,y),(x,y+1)] {
                    if nx>=layout.width || ny>=layout.height {continue;}
                    let b=layout.center(nx,ny);
                    for water in [false,true] {
                        let steps=a.0.abs_diff(b.0).max(a.1.abs_diff(b.1));
                        let mut known=true;
                        for step in 0..=steps {
                            if graph.probes>=budget {graph.budget_exhausted=true;break 'tiles;}
                            graph.probes+=1;
                            let cell=(a.0+if b.0>a.0 {step}else{0},a.1+if b.1>a.1 {step}else{0});
                            if !cell_known(cell,water) {known=false;break;}
                        }
                        if known && connected(a,b,water) {
                            let edge=(y*layout.width+x,ny*layout.width+nx);
                            if water {graph.water.push(edge);}else{graph.ground.push(edge);}
                        }
                    }
                }
            }
        }
        graph
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    #[test]
    fn ap014_rectangles_overlap_clip_and_keep_channels_separate() {
        let l=Layout::new((19,17)).unwrap();
        let mut a=Accumulator::new(l);
        a.add((0,0),9,GROUND);a.add((9,9),1,GROUND);a.add((18,16),0,CONTROL);
        let f=a.finish(7);
        assert_eq!(f.at((0,0)).unwrap()[GROUND],1);
        assert_eq!(f.at((8,8)).unwrap()[GROUND],2);
        assert_eq!(f.at((18,16)).unwrap()[GROUND],0);
        assert_eq!(f.at((18,16)).unwrap()[CONTROL],1);
        assert!(f.at((19,0)).is_none());
        assert_eq!(f.knowledge_at((0,0)),Some(TileKnowledge::Unknown));
    }
    #[test]
    fn ap014_field_matches_naive_tile_intersection() {
        let l=Layout::new((33,25)).unwrap();
        let sources=[((0u16,0u16),17i32),((20,3),6),((32,24),100),((14,18),0)];
        let mut a=Accumulator::new(l);
        for (p,r) in sources {a.add(p,r,AIR);}
        let f=a.finish(99);
        for y in 0..l.height {for x in 0..l.width {
            let (left,top)=((x as u32*l.side) as i32,(y as u32*l.side) as i32);
            let right=(left+l.side as i32-1).min(i32::from(l.extent.0)-1);
            let bottom=(top+l.side as i32-1).min(i32::from(l.extent.1)-1);
            let n=sources.iter().filter(|(p,r)|i32::from(p.0)+r>=left&&i32::from(p.0)-r<=right
                &&i32::from(p.1)+r>=top&&i32::from(p.1)-r<=bottom).count();
            assert_eq!(f.at(l.center(x,y)).unwrap()[AIR],n as u32);
        }}
        assert!(Layout::new((u16::MAX,u16::MAX)).is_some_and(|l|l.width*l.height<=MAX_TILES));
    }
    #[test]
    fn ap014_graph_requires_witnessed_leg_and_bounded_probes() {
        let l=Layout::new((16,8)).unwrap();
        let g=RegionGraph::build(l,100,|p,water|!water&&p.0!=8,|_,_,_|true);
        assert!(g.ground.is_empty()&&g.water.is_empty());
        let g=RegionGraph::build(l,100,|_,water|!water,|_,_,_|true);
        assert_eq!(g.ground,vec![(0,1)]);
        let g=RegionGraph::build(l,2,|_,_|true,|_,_,_|true);
        assert!(g.budget_exhausted&&g.ground.is_empty()&&g.probes==2);
    }
}
