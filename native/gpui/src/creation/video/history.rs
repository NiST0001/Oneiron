//! Project-wide history: a row is actionable only at its undo/redo frontier.
use super::*;

impl CreationPanel {
    pub(in crate::creation) fn viewing_history(&self) -> bool {
        self.page==CreationPage::Video && self.video.desk.tool==layout::Tool::History
    }

    pub(super) fn video_history_panel(&self, window:&mut Window,cx:&mut Context<Self>)->Div {
        let project=&self.data["project"];
        let response=&self.data["videoHistory"];
        let current=response["projectId"]==project["id"] && response["revision"]==project["revision"];
        let mut panel=pane(self.palette,cx);
        let mut bar=style::actions().child(self.action("history-read",crate::i18n::tr("刷新"),window,cx,|p,cx|p.send("project.history",json!({}),cx)));
        for (flag,op) in [("canUndo","undo"),("canRedo","redo")] {
            if self.data[flag]==true {
                let title=if op=="undo"{crate::i18n::tr("撤销")}else{crate::i18n::tr("重做")};
                bar=bar.child(self.action(format!("history-{op}"),title,window,cx,move|p,cx|p.send(op,json!({}),cx)));
            }
        }
        panel=panel.child(bar);
        if !current { return panel; }
        let report=&response["report"];
        for item in rows(&report["items"]) {
            let arrow=if item["direction"]=="undo" {"↶"}else{"↷"};
            let rev=frame(&item["revision"]);
            let author=label(&item["origin"]);
            panel=panel.child(studio::caption(&crate::tr_format!("{arrow} 修订 {rev} · {author}","{arrow} Revision {rev} · {author}"),self.palette));
        }
        let offset=frame(&report["offset"]);
        let mut pages=style::actions();
        for (tag,at,title) in [("prev",(offset>0).then_some((offset-20).max(0)),crate::tr_format!("上一页","Previous")),
            ("next",report["nextOffset"].as_i64(),crate::tr_format!("下一页","Next"))] {
            if let Some(at)=at {
                pages=pages.child(self.action(format!("history-{tag}"),&title,window,cx,move|p,cx|p.send("project.history",json!({"offset":at}),cx)));
            }
        }
        panel.child(pages)
    }
}
