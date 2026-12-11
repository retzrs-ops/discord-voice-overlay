// Discordボイスオーバーレイの設定ドック（Qt6 Widgets）。
// 画面の部品だけをここで作り、中身の処理は Rust 側の dvo_* 関数（dock.rs）に任せる。
// moc を使わないよう Q_OBJECT は使わず、接続はラムダで書く。

#include <QAbstractItemView>
#include <QApplication>
#include <QByteArray>
#include <QDockWidget>
#include <QMainWindow>
#include <QScreen>
#include <QWindow>
#include <QColor>
#include <QColorDialog>
#include <QCheckBox>
#include <QComboBox>
#include <QFileDialog>
#include <QFont>
#include <QFontMetrics>
#include <QFileInfo>
#include <QGroupBox>
#include <QSlider>
#include <QSpinBox>
#include <QFrame>
#include <QGridLayout>
#include <QHBoxLayout>
#include <QHash>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPixmap>
#include <QPushButton>
#include <QRadioButton>
#include <QScrollArea>
#include <QStringList>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>
#include <cstring>
#include <functional>
#include <vector>

extern "C" {
const char *dvo_snapshot_json();
const unsigned char *dvo_avatar_rgba(const char *url, int *w, int *h);
const char *dvo_save_credentials(const char *id, const char *secret);
const char *dvo_clear_credentials();
void dvo_set_scene(const char *name);
void dvo_log_info(const char *msg);
void dvo_set_display(const char *effect, int intensity, const char *color, const char *user_id);
void dvo_set_display_mode(const char *mode);
void dvo_reset_member_display(const char *user_id);
void dvo_set_icon_size(const char *size, const char *user_id);
void dvo_set_flip(int flip, const char *user_id);
void dvo_set_name(const char *mode, int size, const char *align, int gap, int dx, int dy, const char *color, const char *outlineColor, int outline, const char *user_id);
void dvo_arrange();
void dvo_arrange_column();
void dvo_bring_inside();
void dvo_set_member_image(const char *user_id, const char *mode, const char *silent, const char *talk);
const char *dvo_profile_save(const char *path);
const char *dvo_profile_check(const char *path);
const char *dvo_profile_import(const char *path);
void dvo_profile_reset();
}

namespace {

const int kIconSize = 44;
const int kColumns = 6;

const char *kGuideHtml =
	"<p><b>Discordのアプリ登録のしかた</b>（最初の1回だけ・お金はかかりません）</p>"
	"<ol>"
	"<li>ブラウザで <a href=\"https://discord.com/developers/applications\">Discord の開発者ページ（Developer Portal）</a> を開き、Discordのアカウントでログインします。</li>"
	"<li>右上の <b>「新しいアプリケーション」（New Application）</b> を押します。名前は何でもかまいません（例：ボイスオーバーレイ）。規約にチェックして <b>「作成」（Create）</b> を押します。</li>"
	"<li>左の一覧から <b>「OAuth2」</b> を押します。</li>"
	"<li><b>「クライアントID」（Client ID）</b> の横にある <b>コピーのボタン</b> を押し、下の「Client ID」の欄に貼り付けます。</li>"
	"<li><b>「クライアントシークレット」（Client Secret）</b> の <b>「秘密をリセット」（Reset Secret）</b> を押します。このために新しく作ったアプリで押してください。ほかで使っているアプリでは押さないでください。"
	"確認が出たら <b>「実行します！」（Yes, do it!）</b> を押し、表示された文字列を下の「Client Secret」の欄に貼り付けます。"
	"パスワードの入力を求められたら、Discord のパスワードを入れて「送信」を押します（これは Discord の画面です。このソフトには入れません）。"
	"この文字列は<b>一度しか表示されません</b>。見失ったら、もう一度 <b>「秘密をリセット」（Reset Secret）</b> を押してください。</li>"
	"<li>同じ画面の <b>「リダイレクト」（Redirects）</b> で <b>「Redirect を追加」（Add Redirect）</b> を押し、次の文字を入力します。<br><b>http://127.0.0.1</b>。空の欄が増えても気にしなくて大丈夫です。入れるのは1つだけです。</li>"
	"<li><b>「変更を保存」（Save Changes）</b> を<b>必ず押します</b>。押し忘れると、あとで「Missing redirect_uri」というエラーで先に進めません。</li>"
	"<li>Discordのデスクトップアプリを起動したまま、下の <b>保存してつなぐ</b> を押します。Discordに許可の画面が出たら <b>認証</b> を押します。</li>"
	"</ol>";

QString fromUtf8(const char *s)
{
	return s ? QString::fromUtf8(s) : QString();
}

// 押せるアイコン（Q_OBJECT を使わないので、押された時の処理は関数で受け取る）
class ClickLabel : public QLabel {
public:
	std::function<void()> onClick;

protected:
	void mousePressEvent(QMouseEvent *e) override
	{
		if (e->button() == Qt::LeftButton && onClick)
			onClick();
		else
			QLabel::mousePressEvent(e);
	}
};

class OverlayDock : public QWidget {
public:
	OverlayDock() : QWidget(nullptr)
	{
		build();
		refresh();
		auto *timer = new QTimer(this);
		timer->setInterval(250);
		QObject::connect(timer, &QTimer::timeout, this, [this]() { refresh(); });
		timer->start();
	}

private:
	QWidget *page_ = nullptr;
	QScrollArea *scroll_ = nullptr;
	QLabel *status_ = nullptr;
	QPushButton *toggle_ = nullptr;
	QWidget *membersBox_ = nullptr;
	QGridLayout *membersGrid_ = nullptr;
	QWidget *body_ = nullptr;
	QLabel *locked_ = nullptr;
	QWidget *displayBox_ = nullptr;
	QWidget *formBox_ = nullptr;
	QRadioButton *modeShared_ = nullptr;
	QRadioButton *modeIndividual_ = nullptr;
	QLabel *dHead_ = nullptr;
	QLabel *dNote_ = nullptr;
	QPushButton *resetBtn_ = nullptr;
	bool individual_ = false;
	QString shownDisplayKey_;
	QWidget *sceneBox_ = nullptr;
	QPushButton *connBtn_ = nullptr;
	QWidget *connBox_ = nullptr;
	QComboBox *effect_ = nullptr;
	QSlider *intensity_ = nullptr;
	QPushButton *effectColor_ = nullptr;
	QString effectColorVal_ = QStringLiteral("#FFFFFF");
	QComboBox *iconSize_ = nullptr;
	QCheckBox *flipH_ = nullptr;
	QComboBox *nameMode_ = nullptr;
	QSlider *nameSize_ = nullptr;
	QComboBox *nameAlign_ = nullptr;
	QPushButton *nameColor_ = nullptr;
	QPushButton *nameOutlineColor_ = nullptr;
	QSlider *nameOutline_ = nullptr;
	QLabel *nameOutlineVal_ = nullptr;
	QString nameColorVal_ = QStringLiteral("#FFFFFF");
	QString nameOutlineColorVal_ = QStringLiteral("#000000");
	QSlider *nameGap_ = nullptr;
	QSlider *nameDx_ = nullptr;
	QSlider *nameDy_ = nullptr;
	QLabel *nameSizeVal_ = nullptr;
	QLabel *nameGapVal_ = nullptr;
	QLabel *nameDxVal_ = nullptr;
	QLabel *nameDyVal_ = nullptr;
	// 保存してある実際の値。スライダーの範囲の外でも、利用者が動かすまで書き換えない
	int gapVal_ = 4;
	int dxVal_ = 0;
	int dyVal_ = 0;
	QPushButton *profSave_ = nullptr;
	QPushButton *profOpen_ = nullptr;
	QPushButton *profReset_ = nullptr;
	QPushButton *arrange_ = nullptr;
	QPushButton *arrangeColumn_ = nullptr;
	QPushButton *bringInside_ = nullptr;
	bool syncing_ = false;
	bool displayLoaded_ = false;
	bool configured_ = false;
	QPushButton *guideBtn_ = nullptr;
	QLabel *guide_ = nullptr;
	QLineEdit *clientId_ = nullptr;
	QLineEdit *secret_ = nullptr;
	QLabel *saved_ = nullptr;
	QLabel *message_ = nullptr;
	QComboBox *scene_ = nullptr;

	// 参加者ごとの絵の枠
	QGroupBox *pictureBox_ = nullptr;
	QComboBox *picMode_ = nullptr;
	QLabel *silentName_ = nullptr;
	QLabel *talkName_ = nullptr;
	QPushButton *silentPick_ = nullptr;
	QPushButton *silentClear_ = nullptr;
	QPushButton *talkPick_ = nullptr;
	QPushButton *talkClear_ = nullptr;
	QString selectedId_;
	QString selName_;
	QString selSilent_;
	QString selTalk_;
	bool bodyOpen_ = true;
	QString selMode_ = QStringLiteral("avatar");
	QString shownPictureId_;
	QJsonArray lastMembers_;

	struct Slot {
		ClickLabel *label = nullptr;
		QString key;
		QString id;
	};
	std::vector<Slot> slots_;
	QHash<QString, QImage> avatars_;
	QStringList shownScenes_;
	QString shownScene_;
	bool first_ = true;

	void build()
	{
		auto *outer = new QVBoxLayout(this);
		outer->setContentsMargins(0, 0, 0, 0);
		auto *scroll = new QScrollArea(this);
		scroll->setWidgetResizable(true);
		scroll->setFrameShape(QFrame::NoFrame);
		scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
		outer->addWidget(scroll);

		scroll_ = scroll;
		auto *page = new QWidget();
		page_ = page;
		scroll->setWidget(page);
		auto *root = new QVBoxLayout(page);
		root->setContentsMargins(8, 8, 8, 8);
		root->setSpacing(8);

		// 上段：接続の様子と畳むボタン
		auto *top = new QHBoxLayout();
		status_ = new QLabel(QStringLiteral("Discordにつなごうとしています…"));
		status_->setWordWrap(true);
		status_->setMinimumWidth(0);
		status_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		top->addWidget(status_, 1);
		toggle_ = new QPushButton(QStringLiteral("畳む"));
		toggle_->setToolTip(QStringLiteral("設定の部分を畳んだり開いたりします"));
		top->addWidget(toggle_, 0, Qt::AlignTop);
		root->addLayout(top);

		// 参加者
		membersBox_ = new QWidget();
		membersGrid_ = new QGridLayout(membersBox_);
		membersGrid_->setContentsMargins(0, 0, 0, 0);
		membersGrid_->setSpacing(4);
		membersGrid_->setAlignment(Qt::AlignLeft | Qt::AlignTop);
		root->addWidget(membersBox_);

		// 選んだ参加者の絵（参加者を押した時だけ出す）
		pictureBox_ = new QGroupBox();
		auto *pb = new QVBoxLayout(pictureBox_);
		pb->setSpacing(6);
		auto *pnote = new QLabel(QStringLiteral("参加者の絵を押すと、その人の絵を選べます。もう一度押すと選びを外せます。"));
		pnote->setWordWrap(true);
		pnote->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		pb->addWidget(pnote);
		pb->addWidget(new QLabel(QStringLiteral("画像の種類")));
		picMode_ = new QComboBox();
		picMode_->addItem(QStringLiteral("Discordアイコン"), QStringLiteral("avatar"));
		picMode_->addItem(QStringLiteral("画像ファイル"), QStringLiteral("files"));
		pb->addWidget(picMode_);
		auto addPick = [&](const QString &title, QLabel *&nameLabel, QPushButton *&pick, QPushButton *&clear) {
			pb->addWidget(new QLabel(title));
			nameLabel = new QLabel(QStringLiteral("（選んでいません）"));
			nameLabel->setWordWrap(true);
			nameLabel->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
			pb->addWidget(nameLabel);
			auto *row = new QHBoxLayout();
			pick = new QPushButton(QStringLiteral("選ぶ…"));
			clear = new QPushButton(QStringLiteral("外す"));
			row->addWidget(pick);
			row->addWidget(clear);
			row->addStretch(1);
			pb->addLayout(row);
		};
		addPick(QStringLiteral("黙っている時の絵"), silentName_, silentPick_, silentClear_);
		addPick(QStringLiteral("喋っている時の絵（なくても大丈夫です）"), talkName_, talkPick_, talkClear_);
		pictureBox_->setVisible(false);
		root->addWidget(pictureBox_);

		// 畳める部分（上段と参加者の並び以外は、すべてここに入れる）
		body_ = new QWidget();
		auto *b = new QVBoxLayout(body_);
		b->setContentsMargins(0, 0, 0, 0);
		b->setSpacing(6);

		auto hline = []() {
			auto *l = new QFrame();
			l->setFrameShape(QFrame::HLine);
			l->setFrameShadow(QFrame::Sunken);
			return l;
		};
		auto note = [](const QString &text) {
			auto *l = new QLabel(text);
			l->setWordWrap(true);
			l->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
			return l;
		};

		b->addWidget(hline());

		// 表示の設定（全員共通）
		locked_ = note(QStringLiteral("つながってから使えます。下の「接続設定」を済ませてください。"));
		b->addWidget(locked_);

		displayBox_ = new QWidget();
		auto *d = new QVBoxLayout(displayBox_);
		d->setContentsMargins(0, 0, 0, 0);
		d->setSpacing(6);
		auto *dTitle = new QLabel(QStringLiteral("<b>表示の設定</b>"));
		d->addWidget(dTitle);
		auto *modeRow = new QHBoxLayout();
		modeShared_ = new QRadioButton(QStringLiteral("みんな一括"));
		modeShared_->setToolTip(QStringLiteral("文字やアイコンの設定を、全員に同じように使います"));
		modeIndividual_ = new QRadioButton(QStringLiteral("ひとりずつ個別"));
		modeIndividual_->setToolTip(QStringLiteral("参加者の絵を押して選んだ人だけの設定を決めます（決めていない人は、みんな一括の設定になります）"));
		modeShared_->setChecked(true);
		modeRow->addWidget(modeShared_);
		modeRow->addWidget(modeIndividual_);
		modeRow->addStretch(1);
		d->addLayout(modeRow);
		dHead_ = new QLabel();
		dHead_->setWordWrap(true);
		dHead_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		d->addWidget(dHead_);
		dNote_ = note(QStringLiteral("ここで決めると、全員に同じ設定が使われます。"));
		d->addWidget(dNote_);
		auto *form = new QGridLayout();
		form->setContentsMargins(0, 0, 0, 0);
		form->setColumnStretch(1, 1);
		int row = 0;
		auto addRow = [&](const QString &label, QWidget *w) {
			auto *l = new QLabel(label);
			l->setWordWrap(true);
			form->addWidget(l, row, 0);
			form->addWidget(w, row, 1);
			++row;
		};
		// スライダーの右に、いまの値を出す小さなラベルを置く
		auto addSliderRow = [&](const QString &label, QSlider *sl, QLabel *val, const QString &unit) {
			val->setMinimumWidth(56);
			val->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
			auto refresh = [sl, val, unit](int) { val->setText(QStringLiteral("%1 %2").arg(sl->value()).arg(unit)); };
			QObject::connect(sl, &QSlider::valueChanged, val, refresh);
			refresh(0);
			auto *w = new QWidget();
			auto *h = new QHBoxLayout(w);
			h->setContentsMargins(0, 0, 0, 0);
			h->addWidget(sl, 1);
			h->addWidget(val);
			addRow(label, w);
		};
		effect_ = new QComboBox();
		effect_->addItem(QStringLiteral("なし"), QStringLiteral("none"));
		effect_->addItem(QStringLiteral("跳ねる"), QStringLiteral("bounce"));
		effect_->addItem(QStringLiteral("揺れる"), QStringLiteral("shake"));
		effect_->addItem(QStringLiteral("ポップアップ"), QStringLiteral("pop"));
		effect_->addItem(QStringLiteral("縁取り"), QStringLiteral("outline"));
		effect_->addItem(QStringLiteral("光る"), QStringLiteral("glow"));
		addRow(QStringLiteral("喋っている時のエフェクト"), effect_);
		intensity_ = new QSlider(Qt::Horizontal);
		intensity_->setRange(1, 20);
		intensity_->setPageStep(1);
		intensity_->setToolTip(QStringLiteral("1が弱く、20が強い"));
		addRow(QStringLiteral("強度（1:弱い〜20:強い）"), intensity_);
		effectColor_ = new QPushButton();
		effectColor_->setFixedSize(48, 22);
		effectColor_->setToolTip(QStringLiteral("縁取り・光るの色です。押すと色を選べます"));
		addRow(QStringLiteral("強調の色"), effectColor_);
		paintSwatch(effectColor_, effectColorVal_);
		iconSize_ = new QComboBox();
		iconSize_->addItem(QStringLiteral("大"), QStringLiteral("large"));
		iconSize_->addItem(QStringLiteral("中"), QStringLiteral("medium"));
		iconSize_->addItem(QStringLiteral("小"), QStringLiteral("small"));
		iconSize_->addItem(QStringLiteral("そのまま"), QStringLiteral("keep"));
		iconSize_->setCurrentIndex(3);
		iconSize_->setToolTip(QStringLiteral("Discordのアイコンの人だけ、大きさがそろいます。画像ファイルの人は変わりません"));
		addRow(QStringLiteral("アイコンの大きさ"), iconSize_);
		flipH_ = new QCheckBox(QStringLiteral("左右反転"));
		flipH_->setToolTip(QStringLiteral("アイコンと絵を左右反対にします"));
		form->addWidget(flipH_, row, 0, 1, 2);
		++row;
		nameMode_ = new QComboBox();
		nameMode_->addItem(QStringLiteral("なし"), QStringLiteral("none"));
		nameMode_->addItem(QStringLiteral("絵の下"), QStringLiteral("below"));
		nameMode_->addItem(QStringLiteral("絵の上"), QStringLiteral("above"));
		nameMode_->addItem(QStringLiteral("自由"), QStringLiteral("free"));
		nameMode_->setToolTip(QStringLiteral("Discordの名前を、絵といっしょに表示します"));
		addRow(QStringLiteral("名前の表示"), nameMode_);
		nameSize_ = new QSlider(Qt::Horizontal);
		nameSize_->setRange(5, 40);
		nameSize_->setPageStep(1);
		nameSize_->setValue(15);
		nameSize_->setToolTip(QStringLiteral("絵の幅に対する、名前の文字の大きさです。右に行くほど大きくなります"));
		nameSizeVal_ = new QLabel();
		addSliderRow(QStringLiteral("名前の文字の大きさ"), nameSize_, nameSizeVal_, QStringLiteral("%"));
		nameColor_ = new QPushButton();
		nameColor_->setFixedSize(48, 22);
		nameColor_->setToolTip(QStringLiteral("名前の文字の色です。押すと色を選べます"));
		addRow(QStringLiteral("名前の文字の色"), nameColor_);
		nameOutlineColor_ = new QPushButton();
		nameOutlineColor_->setFixedSize(48, 22);
		nameOutlineColor_->setToolTip(QStringLiteral("名前のふちどりの色です。押すと色を選べます"));
		addRow(QStringLiteral("ふちどりの色"), nameOutlineColor_);
		nameOutline_ = new QSlider(Qt::Horizontal);
		nameOutline_->setRange(0, 10);
		nameOutline_->setPageStep(1);
		nameOutline_->setValue(3);
		nameOutline_->setToolTip(QStringLiteral("ふちどりの太さです。0にするとふちどりなしになります"));
		nameOutlineVal_ = new QLabel();
		addSliderRow(QStringLiteral("ふちどりの太さ"), nameOutline_, nameOutlineVal_, QStringLiteral("px"));
		nameAlign_ = new QComboBox();
		nameAlign_->addItem(QStringLiteral("左そろえ"), QStringLiteral("left"));
		nameAlign_->addItem(QStringLiteral("中央"), QStringLiteral("center"));
		nameAlign_->addItem(QStringLiteral("右そろえ"), QStringLiteral("right"));
		addRow(QStringLiteral("名前の左右の位置"), nameAlign_);
		nameGap_ = new QSlider(Qt::Horizontal);
		nameGap_->setRange(0, 200);
		nameGap_->setPageStep(10);
		nameGap_->setValue(4);
		nameGap_->setToolTip(QStringLiteral("絵と名前のあいだの広さです"));
		nameGapVal_ = new QLabel();
		addSliderRow(QStringLiteral("絵との間隔"), nameGap_, nameGapVal_, QStringLiteral("px"));
		nameDx_ = new QSlider(Qt::Horizontal);
		nameDx_->setRange(-1000, 1000);
		nameDx_->setPageStep(50);
		nameDx_->setToolTip(QStringLiteral("絵の左上から右へのずれです。マイナスで左へ動きます"));
		nameDxVal_ = new QLabel();
		addSliderRow(QStringLiteral("自由：横のずれ"), nameDx_, nameDxVal_, QStringLiteral("px"));
		nameDy_ = new QSlider(Qt::Horizontal);
		nameDy_->setRange(-1000, 1000);
		nameDy_->setPageStep(50);
		nameDy_->setToolTip(QStringLiteral("絵の左上から下へのずれです。マイナスで上へ動きます"));
		nameDyVal_ = new QLabel();
		addSliderRow(QStringLiteral("自由：縦のずれ"), nameDy_, nameDyVal_, QStringLiteral("px"));
		formBox_ = new QWidget();
		formBox_->setLayout(form);
		d->addWidget(formBox_);
		resetBtn_ = new QPushButton(QStringLiteral("共通設定に戻す"));
		resetBtn_->setToolTip(QStringLiteral("この人だけの設定を消して、みんな一括の設定を使うようにします"));
		resetBtn_->setVisible(false);
		d->addWidget(resetBtn_);
		d->addWidget(note(QStringLiteral("アイコンの大きさは、Discordのアイコンを使っている人だけに効きます。")));
		auto *arrangeRow = new QHBoxLayout();
		arrange_ = new QPushButton(QStringLiteral("横に整列"));
		arrange_->setToolTip(QStringLiteral("全員を、入った順に左から右へ、下をそろえて並べ直します（押した時だけ動きます）"));
		arrangeColumn_ = new QPushButton(QStringLiteral("縦に整列"));
		arrangeColumn_->setToolTip(QStringLiteral("全員を、入った順に上から下へ、左をそろえて並べ直します（押した時だけ動きます）"));
		bringInside_ = new QPushButton(QStringLiteral("画面内に呼ぶ"));
		bringInside_->setToolTip(QStringLiteral("画面の外に出てしまった人だけを、大きさはそのままで画面の中へ呼び戻します（押した時だけ動きます）"));
		arrangeRow->addWidget(arrange_);
		arrangeRow->addWidget(arrangeColumn_);
		arrangeRow->addWidget(bringInside_);
		d->addLayout(arrangeRow);
		b->addWidget(displayBox_);

		// 参加者を並べるシーン
		sceneBox_ = new QWidget();
		auto *sc = new QVBoxLayout(sceneBox_);
		sc->setContentsMargins(0, 0, 0, 0);
		sc->setSpacing(6);
		sc->addWidget(hline());
		sc->addWidget(new QLabel(QStringLiteral("参加者を並べるシーン")));
		scene_ = new QComboBox();
		scene_->setPlaceholderText(QStringLiteral("（まだ決まっていません）"));
		scene_->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
		scene_->setMinimumContentsLength(8);
		sc->addWidget(scene_);
		sc->addWidget(note(QStringLiteral("変えると、いま並んでいる人は新しいシーンに移ります。")));
		b->addWidget(sceneBox_);

		// プロファイル（設定一式の保存・開く・初期化）
		b->addWidget(hline());
		b->addWidget(new QLabel(QStringLiteral("プロファイル")));
		auto *profRow = new QHBoxLayout();
		profSave_ = new QPushButton(QStringLiteral("保存…"));
		profSave_->setToolTip(QStringLiteral("いまの表示の設定・個別の設定・位置と大きさ・絵の指定を、ファイルに保存します（接続の情報は入りません）"));
		profOpen_ = new QPushButton(QStringLiteral("開く…"));
		profOpen_->setToolTip(QStringLiteral("保存したファイルを開いて、設定をそっくり置き換えます"));
		profReset_ = new QPushButton(QStringLiteral("初期化"));
		profReset_->setToolTip(QStringLiteral("設定を、はじめの状態に戻します（接続の情報は消えません）"));
		profRow->addWidget(profSave_);
		profRow->addWidget(profOpen_);
		profRow->addWidget(profReset_);
		b->addLayout(profRow);

		// 接続設定（最初の1回だけ使う）
		b->addWidget(hline());
		connBtn_ = new QPushButton(QStringLiteral("接続設定 ▸"));
		b->addWidget(connBtn_);
		connBox_ = new QWidget();
		auto *c = new QVBoxLayout(connBox_);
		c->setContentsMargins(0, 0, 0, 0);
		c->setSpacing(6);

		guideBtn_ = new QPushButton(QStringLiteral("Discordアプリ登録の手順を見る"));
		c->addWidget(guideBtn_);
		guide_ = new QLabel(QString::fromUtf8(kGuideHtml));
		guide_->setTextFormat(Qt::RichText);
		guide_->setWordWrap(true);
		guide_->setOpenExternalLinks(true);
		guide_->setTextInteractionFlags(Qt::TextBrowserInteraction);
		guide_->setMinimumWidth(0);
		guide_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		guide_->setVisible(false);
		c->addWidget(guide_);

		c->addWidget(new QLabel(QStringLiteral("Client ID")));
		clientId_ = new QLineEdit();
		clientId_->setPlaceholderText(QStringLiteral("数字だけの長い番号"));
		c->addWidget(clientId_);
		c->addWidget(new QLabel(QStringLiteral("Client Secret")));
		secret_ = new QLineEdit();
		secret_->setEchoMode(QLineEdit::Password);
		c->addWidget(secret_);

		saved_ = new QLabel();
		saved_->setWordWrap(true);
		saved_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		c->addWidget(saved_);

		auto *saveBtn = new QPushButton(QStringLiteral("保存してつなぐ"));
		c->addWidget(saveBtn);
		auto *clearBtn = new QPushButton(QStringLiteral("接続の情報を消す"));
		c->addWidget(clearBtn);
		message_ = new QLabel();
		message_->setWordWrap(true);
		message_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		message_->setVisible(false);
		c->addWidget(message_);
		b->addWidget(connBox_);
		connBox_->setVisible(false);

		root->addWidget(body_);
		root->addStretch(1);

		// 操作
		QObject::connect(toggle_, &QPushButton::clicked, this, [this]() { setBodyVisible(!body_->isVisible()); });
		QObject::connect(connBtn_, &QPushButton::clicked, this, [this]() { setConnVisible(!connBox_->isVisible()); });
		QObject::connect(guideBtn_, &QPushButton::clicked, this, [this]() { setGuideVisible(!guide_->isVisible()); });
		QObject::connect(saveBtn, &QPushButton::clicked, this, [this]() { onSave(); });
		QObject::connect(clearBtn, &QPushButton::clicked, this, [this]() { onClear(); });
		QObject::connect(picMode_, &QComboBox::currentIndexChanged, this, [this](int) { onPictureChanged(); });
		QObject::connect(silentPick_, &QPushButton::clicked, this, [this]() { pickFile(selSilent_, QStringLiteral("黙っている時の絵を選んでください")); });
		QObject::connect(talkPick_, &QPushButton::clicked, this, [this]() { pickFile(selTalk_, QStringLiteral("喋っている時の絵を選んでください")); });
		QObject::connect(silentClear_, &QPushButton::clicked, this, [this]() { selSilent_.clear(); onPictureChanged(); });
		QObject::connect(talkClear_, &QPushButton::clicked, this, [this]() { selTalk_.clear(); onPictureChanged(); });
		QObject::connect(modeShared_, &QRadioButton::toggled, this, [this](bool) { onModeChanged(); });
		QObject::connect(resetBtn_, &QPushButton::clicked, this, [this]() {
			if (selectedId_.isEmpty())
				return;
			dvo_reset_member_display(selectedId_.toUtf8().constData());
			shownDisplayKey_.clear();
			syncPicture();
		});
		QObject::connect(effect_, &QComboBox::currentIndexChanged, this, [this](int) { onDisplayChanged(); });
		QObject::connect(intensity_, &QSlider::valueChanged, this, [this](int) { onDisplayChanged(); });
		QObject::connect(iconSize_, &QComboBox::currentIndexChanged, this, [this](int) {
			if (syncing_)
				return;
			dvo_set_icon_size(iconSize_->currentData().toString().toUtf8().constData(), targetId().constData());
		});
		QObject::connect(flipH_, &QCheckBox::toggled, this, [this](bool on) {
			if (syncing_)
				return;
			dvo_set_flip(on ? 1 : 0, targetId().constData());
		});
		for (QComboBox *c : {nameMode_, nameAlign_})
			QObject::connect(c, &QComboBox::currentIndexChanged, this, [this](int) { onNameChanged(); });
		QObject::connect(effectColor_, &QPushButton::clicked, this, [this]() {
			const QColor c = QColorDialog::getColor(QColor(effectColorVal_), this, QStringLiteral("強調の色を選んでください"));
			if (!c.isValid())
				return;
			effectColorVal_ = c.name(QColor::HexRgb).toUpper();
			onDisplayChanged();
		});
		QObject::connect(nameColor_, &QPushButton::clicked, this, [this]() { pickNameColor(nameColorVal_, QStringLiteral("名前の文字の色を選んでください")); });
		QObject::connect(nameOutlineColor_, &QPushButton::clicked, this, [this]() { pickNameColor(nameOutlineColorVal_, QStringLiteral("ふちどりの色を選んでください")); });
		QObject::connect(nameOutline_, &QSlider::valueChanged, this, [this](int) { onNameChanged(); });
		QObject::connect(nameSize_, &QSlider::valueChanged, this, [this](int) { onNameChanged(); });
		QObject::connect(nameGap_, &QSlider::valueChanged, this, [this](int v) { if (!syncing_) gapVal_ = v; onNameChanged(); });
		QObject::connect(nameDx_, &QSlider::valueChanged, this, [this](int v) { if (!syncing_) dxVal_ = v; onNameChanged(); });
		QObject::connect(nameDy_, &QSlider::valueChanged, this, [this](int v) { if (!syncing_) dyVal_ = v; onNameChanged(); });
		QObject::connect(profSave_, &QPushButton::clicked, this, [this]() { onProfileSave(); });
		QObject::connect(profOpen_, &QPushButton::clicked, this, [this]() { onProfileOpen(); });
		QObject::connect(profReset_, &QPushButton::clicked, this, [this]() { onProfileReset(); });
		QObject::connect(arrange_, &QPushButton::clicked, this, []() { dvo_arrange(); });
		QObject::connect(arrangeColumn_, &QPushButton::clicked, this, []() { dvo_arrange_column(); });
		QObject::connect(bringInside_, &QPushButton::clicked, this, []() { dvo_bring_inside(); });
		QObject::connect(scene_, &QComboBox::activated, this, [this](int index) {
			const QString name = scene_->itemData(index).toString();
			if (name.isEmpty())
				return;
			dvo_set_scene(name.toUtf8().constData());
			shownScene_ = name;
		});
	}

	// 中身に合わせてドックの高さを整える（レイアウト確定後に1回測る）
	void fitToContent()
	{
		QTimer::singleShot(0, this, [this]() {
			if (!page_ || !scroll_)
				return;
			if (page_->layout())
				page_->layout()->activate();
			QLayout *lay = page_->layout();
			const int vw = qMax(1, scroll_->viewport()->width());
			int contentH = page_->sizeHint().height();
			if (lay) {
				// 折り返す文字の高さは、幅が決まらないと分からない
				contentH = lay->hasHeightForWidth() ? lay->totalHeightForWidth(vw) : lay->sizeHint().height();
			}
			QWidget *w = parentWidget();
			QDockWidget *dock = nullptr;
			while (w && !(dock = qobject_cast<QDockWidget *>(w)))
				w = w->parentWidget();
			if (!dock)
				return;
			// 中身の量に依らない余白：ドック全体とスクロール領域の高さの差（タイトル・枠）＋スクロール領域の枠
			const int chrome = qMax(0, dock->height() - scroll_->height()) + scroll_->frameWidth() * 2;
			int maxH = 16777215;
			if (QScreen *scr = dock->screen())
				maxH = scr->availableGeometry().height();
			int want = qMin(contentH + chrome, maxH);
			want = qMax(want, 60);
			const QByteArray logMsg = QStringLiteral("大きさ調整: %1 contentH=%2 chrome=%3 want=%4 now=%5 viewW=%6 %7")
							  .arg(bodyOpen_ ? QStringLiteral("開") : QStringLiteral("畳"))
							  .arg(contentH).arg(chrome).arg(want).arg(dock->height()).arg(vw)
							  .arg(dock->isFloating() ? QStringLiteral("floating") : QStringLiteral("docked"))
							  .toUtf8();
			dvo_log_info(logMsg.constData());
			if (dock->isFloating()) {
				dock->resize(dock->width(), want);
				return;
			}
			// 並べて固定した状態：親のメインウィンドウに高さを頼む
			QWidget *p = dock->parentWidget();
			QMainWindow *mw = nullptr;
			while (p && !(mw = qobject_cast<QMainWindow *>(p)))
				p = p->parentWidget();
			if (!mw)
				return;
			const Qt::DockWidgetArea area = mw->dockWidgetArea(dock);
			if (area == Qt::TopDockWidgetArea || area == Qt::BottomDockWidgetArea)
				return; // 上下に置かれた時は高さを決められないので触らない
			mw->resizeDocks({dock}, {want}, Qt::Vertical);
		});
	}

	// ドック全体の畳む／開く（接続設定の開き具合は、そのまま覚えている）
	void setBodyVisible(bool v)
	{
		bodyOpen_ = v;
		body_->setVisible(v);
		pictureBox_->setVisible(v && !selectedId_.isEmpty());
		toggle_->setText(v ? QStringLiteral("畳む") : QStringLiteral("開く"));
		fitToContent();
	}

	// 接続設定の枠の出し入れ（ドック全体の畳む／開くとは別）
	void setConnVisible(bool v)
	{
		connBox_->setVisible(v);
		connBtn_->setText(v ? QStringLiteral("接続設定 ▾") : QStringLiteral("接続設定 ▸"));
		fitToContent();
	}

	void setGuideVisible(bool v)
	{
		guide_->setVisible(v);
		guideBtn_->setText(v ? QStringLiteral("手順を隠す") : QStringLiteral("Discordアプリ登録の手順を見る"));
		fitToContent();
	}

	// 表示の設定の編集先。共通設定なら空、ひとりずつ個別なら選んだ人のID
	QByteArray targetId() const
	{
		return individual_ ? selectedId_.toUtf8() : QByteArray();
	}

	// モードの切り替え（保存して、欄を作り直す）
	void onModeChanged()
	{
		if (syncing_)
			return;
		individual_ = modeIndividual_->isChecked();
		dvo_set_display_mode(individual_ ? "individual" : "shared");
		shownDisplayKey_.clear();
		syncPicture();
	}

	// モードと選んだ人に合わせて、表示の設定の欄の見出し・灰色・値を整える
	void syncDisplayEditor()
	{
		const QString key = (individual_ ? QStringLiteral("i|") : QStringLiteral("s|")) + selectedId_;
		if (key == shownDisplayKey_)
			return;
		shownDisplayKey_ = key;
		const QJsonObject o = QJsonDocument::fromJson(QByteArray(dvo_snapshot_json())).object();
		QJsonObject d = o["display"].toObject();
		if (!individual_) {
			dHead_->setVisible(false);
			dNote_->setText(QStringLiteral("ここで決めると、全員に同じ設定が使われます。"));
			formBox_->setEnabled(true);
			resetBtn_->setVisible(false);
		} else if (selectedId_.isEmpty()) {
			dHead_->setText(QStringLiteral("<b>参加者を選んでください</b>"));
			dHead_->setVisible(true);
			dNote_->setText(QStringLiteral("上の参加者の絵を押すと、その人だけの設定を変えられます。"));
			formBox_->setEnabled(false);
			resetBtn_->setVisible(false);
		} else {
			for (const QJsonValue &v : o["members"].toArray()) {
				const QJsonObject m = v.toObject();
				if (m["id"].toString() == selectedId_) {
					d = m["display"].toObject();
					dHead_->setText(QStringLiteral("<b>%1さんの設定</b>").arg(m["name"].toString().toHtmlEscaped()));
					break;
				}
			}
			dHead_->setVisible(true);
			dNote_->setText(QStringLiteral("この人だけの設定です。変えていない人は、みんな一括の設定で表示されます。"));
			formBox_->setEnabled(true);
			resetBtn_->setVisible(true);
		}
		loadDisplay(d);
		fitToContent();
	}

	// 変えたらすぐ反映して保存する
	void onDisplayChanged()
	{
		paintSwatch(effectColor_, effectColorVal_);
		if (syncing_)
			return;
		const QByteArray e = effect_->currentData().toString().toUtf8();
		const QByteArray ec = effectColorVal_.toUtf8();
		dvo_set_display(e.constData(), intensity_->value(), ec.constData(), targetId().constData());
	}

	// 色見本ボタンの見た目
	void paintSwatch(QPushButton *b, const QString &color)
	{
		b->setStyleSheet(QStringLiteral("QPushButton { background-color: %1; border: 1px solid #888; }").arg(color));
	}

	void pickNameColor(QString &target, const QString &title)
	{
		const QColor c = QColorDialog::getColor(QColor(target), this, title);
		if (!c.isValid())
			return;
		target = c.name(QColor::HexRgb).toUpper();
		onNameChanged();
	}

	// 名前の設定。使わない項目は灰色にする
	void onNameChanged()
	{
		const QString mode = nameMode_->currentData().toString();
		const bool hasGap = mode == QStringLiteral("below") || mode == QStringLiteral("above");
		const bool isFree = mode == QStringLiteral("free");
		const bool hasName = mode != QStringLiteral("none");
		paintSwatch(nameColor_, nameColorVal_);
		paintSwatch(nameOutlineColor_, nameOutlineColorVal_);
		nameColor_->setEnabled(hasName);
		nameOutlineColor_->setEnabled(hasName);
		nameOutline_->setEnabled(hasName);
		nameOutlineVal_->setEnabled(hasName);
		nameSize_->setEnabled(mode != QStringLiteral("none"));
		nameSizeVal_->setEnabled(mode != QStringLiteral("none"));
		nameAlign_->setEnabled(hasGap);
		nameGap_->setEnabled(hasGap);
		nameGapVal_->setEnabled(hasGap);
		nameDx_->setEnabled(isFree);
		nameDxVal_->setEnabled(isFree);
		nameDy_->setEnabled(isFree);
		nameDyVal_->setEnabled(isFree);
		if (syncing_)
			return;
		dvo_set_name(mode.toUtf8().constData(), nameSize_->value(),
			     nameAlign_->currentData().toString().toUtf8().constData(), gapVal_, dxVal_, dyVal_,
			     nameColorVal_.toUtf8().constData(), nameOutlineColorVal_.toUtf8().constData(), nameOutline_->value(), targetId().constData());
	}

	// 保存してある設定を画面に写す（最初の1回だけ。あとは画面が正）
	void loadDisplay(const QJsonObject &d)
	{
		syncing_ = true;
		effect_->setCurrentIndex(qMax(0, effect_->findData(d["effect"].toString())));
		intensity_->setValue(d["intensity"].toInt(10));
		effectColorVal_ = d["effect_color"].toString(QStringLiteral("#FFFFFF"));
		paintSwatch(effectColor_, effectColorVal_);
		iconSize_->setCurrentIndex(qMax(0, iconSize_->findData(d["icon_size"].toString())));
		flipH_->setChecked(d["flip_h"].toBool(false));
		nameMode_->setCurrentIndex(qMax(0, nameMode_->findData(d["name_mode"].toString())));
		nameSize_->setValue(d["name_size"].toInt(15));
		nameAlign_->setCurrentIndex(qMax(0, nameAlign_->findData(d["name_align"].toString())));
		nameColorVal_ = d["name_color"].toString(QStringLiteral("#FFFFFF"));
		nameOutlineColorVal_ = d["name_outline_color"].toString(QStringLiteral("#000000"));
		nameOutline_->setValue(d["name_outline"].toInt(3));
		gapVal_ = d["name_gap"].toInt(4);
		dxVal_ = d["name_dx"].toInt(0);
		dyVal_ = d["name_dy"].toInt(0);
		nameGap_->setValue(gapVal_);
		nameDx_->setValue(dxVal_);
		nameDy_->setValue(dyVal_);
		syncing_ = false;
		onNameChanged();
	}

	// 絵の枠の中身を、選んだ人の保存値で埋める
	void fillPicture()
	{
		syncing_ = true;
		picMode_->setCurrentIndex(qMax(0, picMode_->findData(selMode_)));
		syncing_ = false;
		showFile(silentName_, silentClear_, selSilent_);
		showFile(talkName_, talkClear_, selTalk_);
		// 選ぶボタンはいつでも押せる（選ぶと、種類が「画像ファイル」に自動で切り替わる）
		silentPick_->setEnabled(true);
		talkPick_->setEnabled(true);
		pictureBox_->setTitle(QStringLiteral("%1さんの絵").arg(selName_));
	}

	void showFile(QLabel *label, QPushButton *clear, const QString &path)
	{
		label->setText(path.isEmpty() ? QStringLiteral("（選んでいません）") : QFileInfo(path).fileName());
		label->setToolTip(path);
		clear->setEnabled(!path.isEmpty());
	}

	// 変えたらすぐ保存し、並んでいるソースにも反映する
	void onPictureChanged()
	{
		if (syncing_ || selectedId_.isEmpty())
			return;
		selMode_ = picMode_->currentData().toString();
		fillPicture();
		dvo_set_member_image(selectedId_.toUtf8().constData(), selMode_.toUtf8().constData(), selSilent_.toUtf8().constData(),
				     selTalk_.toUtf8().constData());
	}

	void pickFile(QString &target, const QString &title)
	{
		const QString start = target.isEmpty() ? QString() : QFileInfo(target).absolutePath();
		const QString path = QFileDialog::getOpenFileName(this, title, start,
								  QStringLiteral("画像 (*.png *.jpg *.jpeg *.gif *.webp *.bmp);;すべてのファイル (*.*)"));
		if (path.isEmpty())
			return;
		target = path;
		// ファイルを選んだら、種類を「画像ファイル」にする（そのままでは絵が使われないため）
		syncing_ = true;
		picMode_->setCurrentIndex(qMax(0, picMode_->findData(QStringLiteral("files"))));
		syncing_ = false;
		onPictureChanged();
	}

	void selectMember(const QString &id)
	{
		selectedId_ = (selectedId_ == id) ? QString() : id;
		for (Slot &s : slots_)
			s.key.clear(); // 枠の見た目を描き直す
		syncPicture();
	}

	// 選んだ人の様子を、最新の一覧から写す（選んだ直後と、人が抜けた時）
	void syncPicture()
	{
		bool found = false;
		if (!selectedId_.isEmpty()) {
			for (const QJsonValue &v : lastMembers_) {
				const QJsonObject m = v.toObject();
				if (m["id"].toString() != selectedId_)
					continue;
				found = true;
				if (shownPictureId_ != selectedId_) {
					selName_ = m["name"].toString();
					selMode_ = m["image_mode"].toString();
					selSilent_ = m["img_silent"].toString();
					selTalk_ = m["img_talk"].toString();
					shownPictureId_ = selectedId_;
					fillPicture();
				}
				break;
			}
		}
		if (!found) {
			selectedId_.clear();
			shownPictureId_.clear();
		}
		syncDisplayEditor();
		const bool wasShown = !pictureBox_->isHidden();
		pictureBox_->setVisible(found && bodyOpen_);
		updateMembers(lastMembers_);
		if (wasShown != !pictureBox_->isHidden())
			fitToContent();
	}

	void showMessage(const QString &text, bool error)
	{
		message_->setText(text);
		message_->setStyleSheet(error ? QStringLiteral("color: #e05d5d;") : QStringLiteral("color: #4fb06d;"));
		message_->setVisible(!text.isEmpty());
	}

	void onSave()
	{
		const QByteArray id = clientId_->text().toUtf8();
		const QByteArray secret = secret_->text().toUtf8();
		const QString err = fromUtf8(dvo_save_credentials(id.constData(), secret.constData()));
		if (!err.isEmpty()) {
			showMessage(err, true);
			return;
		}
		secret_->clear();
		// うまくいったら接続設定をたたむ（入力途中の欄は消さない）
		showMessage(QString(), false);
		setConnVisible(false);
	}

	// 「はい」「いいえ」の確認（既定は「いいえ」）
	bool confirm(const QString &text, const QString &yesText)
	{
		QMessageBox box(QMessageBox::Question, QStringLiteral("確認"), text, QMessageBox::NoButton, this);
		QPushButton *yes = box.addButton(yesText, QMessageBox::AcceptRole);
		QPushButton *no = box.addButton(QStringLiteral("やめる"), QMessageBox::RejectRole);
		box.setDefaultButton(no);
		box.exec();
		return box.clickedButton() == yes;
	}

	// 設定が丸ごと変わった後に、ドックの表示も読み直す
	void reloadAfterProfile()
	{
		displayLoaded_ = false;
		shownDisplayKey_.clear();
		refresh();
	}

	void onProfileSave()
	{
		const QString path = QFileDialog::getSaveFileName(this, QStringLiteral("設定を保存"), QStringLiteral("ボイスオーバーレイ設定.dvoprofile.json"),
								  QStringLiteral("ボイスオーバーレイの設定 (*.dvoprofile.json);;すべてのファイル (*.*)"));
		if (path.isEmpty())
			return;
		const QString err = fromUtf8(dvo_profile_save(path.toUtf8().constData()));
		if (!err.isEmpty())
			QMessageBox::warning(this, QStringLiteral("保存できません"), err);
		else
			QMessageBox::information(this, QStringLiteral("保存しました"), QStringLiteral("設定を保存しました。"));
	}

	void onProfileOpen()
	{
		const QString path = QFileDialog::getOpenFileName(this, QStringLiteral("設定を開く"), QString(),
								  QStringLiteral("ボイスオーバーレイの設定 (*.json);;すべてのファイル (*.*)"));
		if (path.isEmpty())
			return;
		const QByteArray p = path.toUtf8();
		const QString err = fromUtf8(dvo_profile_check(p.constData()));
		if (!err.isEmpty()) {
			QMessageBox::warning(this, QStringLiteral("開けません"), err);
			return;
		}
		if (!confirm(QStringLiteral("いまの設定を置き換えます。よろしいですか？"), QStringLiteral("置き換える")))
			return;
		const QJsonObject r = QJsonDocument::fromJson(QByteArray(dvo_profile_import(p.constData()))).object();
		const QString msg = r["message"].toString();
		if (r["ok"].toBool()) {
			reloadAfterProfile();
			QMessageBox::information(this, QStringLiteral("読み込みました"), msg);
		} else {
			QMessageBox::warning(this, QStringLiteral("開けません"), msg.isEmpty() ? QStringLiteral("このファイルは読み込めません") : msg);
		}
	}

	void onProfileReset()
	{
		if (!confirm(QStringLiteral("表示設定・個別設定・位置と大きさ・絵の指定を、すべて初期の状態に戻します。接続の情報は消えません。よろしいですか？"),
			     QStringLiteral("初期に戻す")))
			return;
		dvo_profile_reset();
		reloadAfterProfile();
	}

	void onClear()
	{
		if (!configured_) {
			showMessage(QStringLiteral("消す情報はありません。"), false);
			return;
		}
		QMessageBox box(QMessageBox::Question, QStringLiteral("確認"),
				QStringLiteral("保存した Client ID と Client Secret を消します。Discordとの接続も止まります。\nよろしいですか？"),
				QMessageBox::NoButton, this);
		QPushButton *yes = box.addButton(QStringLiteral("消す"), QMessageBox::AcceptRole);
		QPushButton *no = box.addButton(QStringLiteral("やめる"), QMessageBox::RejectRole);
		box.setDefaultButton(no);
		box.exec();
		if (box.clickedButton() != yes)
			return;
		const QString err = fromUtf8(dvo_clear_credentials());
		if (!err.isEmpty()) {
			showMessage(err, true);
			return;
		}
		clientId_->clear();
		secret_->clear();
		showMessage(QStringLiteral("接続の情報を消しました。もう一度つなぐには、入れ直してください。"), false);
		setConnVisible(true);
	}

	QImage avatarFor(const QString &url)
	{
		auto it = avatars_.find(url);
		if (it != avatars_.end())
			return it.value();
		// 入れ替わる人が多くても増え続けないよう、上限を超えたら捨てて取り直す
		if (avatars_.size() >= 64)
			avatars_.clear();
		int w = 0, h = 0;
		const unsigned char *p = dvo_avatar_rgba(url.toUtf8().constData(), &w, &h);
		if (!p || w <= 0 || h <= 0)
			return QImage();
		QImage img = QImage(p, w, h, w * 4, QImage::Format_RGBA8888_Premultiplied).copy();
		avatars_.insert(url, img);
		return img;
	}

	QPixmap makeIcon(const QImage &img, const QString &name, bool speaking, bool selected)
	{
		const qreal dpr = devicePixelRatioF();
		QPixmap pm(QSize(int(kIconSize * dpr), int(kIconSize * dpr)));
		pm.setDevicePixelRatio(dpr);
		pm.fill(Qt::transparent);
		QPainter p(&pm);
		p.setRenderHint(QPainter::Antialiasing);
		p.setRenderHint(QPainter::SmoothPixmapTransform);
		const int ring = 3;
		const QRectF inner(ring + 1, ring + 1, kIconSize - 2 * (ring + 1), kIconSize - 2 * (ring + 1));
		if (speaking) {
			QPen pen(QColor(0x3b, 0xa5, 0x5d));
			pen.setWidth(ring);
			p.setPen(pen);
			p.setBrush(Qt::NoBrush);
			p.drawEllipse(QRectF(ring / 2.0 + 0.5, ring / 2.0 + 0.5, kIconSize - ring - 1, kIconSize - ring - 1));
		}
		if (selected) {
			// 選んでいる人の目印（外側の枠）
			QPen pen(QColor(0xf0, 0xb2, 0x32));
			pen.setWidth(2);
			p.setPen(pen);
			p.setBrush(Qt::NoBrush);
			p.drawRoundedRect(QRectF(1, 1, kIconSize - 2, kIconSize - 2), 6, 6);
		}
		QPainterPath clip;
		clip.addEllipse(inner);
		p.setClipPath(clip);
		if (!img.isNull()) {
			p.drawImage(inner, img);
		} else {
			p.fillRect(inner, QColor(0x58, 0x65, 0xf2));
			p.setPen(Qt::white);
			QFont f = font();
			f.setBold(true);
			f.setPixelSize(18);
			p.setFont(f);
			p.drawText(inner, Qt::AlignCenter, name.left(1));
		}
		return pm;
	}

	void updateMembers(const QJsonArray &members)
	{
		while (slots_.size() > size_t(members.size())) {
			delete slots_.back().label;
			slots_.pop_back();
		}
		while (slots_.size() < size_t(members.size())) {
			auto *l = new ClickLabel();
			l->setCursor(Qt::PointingHandCursor);
			l->setFixedSize(kIconSize, kIconSize);
			const int i = int(slots_.size());
			membersGrid_->addWidget(l, i / kColumns, i % kColumns);
			Slot slot;
			slot.label = l;
			slots_.push_back(slot);
			l->onClick = [this, i]() { selectMember(slots_[size_t(i)].id); };
		}
		for (int i = 0; i < members.size(); ++i) {
			const QJsonObject m = members[i].toObject();
			const QString name = m["name"].toString();
			const QString url = m["avatar_url"].toString();
			const bool speaking = m["speaking"].toBool();
			const QImage img = avatarFor(url);
			const bool selected = !selectedId_.isEmpty() && m["id"].toString() == selectedId_;
			const QString key = m["id"].toString() + (selected ? QStringLiteral("|sel|") : QStringLiteral("|")) + (img.isNull() ? QStringLiteral("0") : QStringLiteral("1")) +
					    (speaking ? QStringLiteral("|s") : QStringLiteral("|q")) + name;
			Slot &s = slots_[size_t(i)];
			if (s.key == key)
				continue;
			s.key = key;
			s.id = m["id"].toString();
			s.label->setPixmap(makeIcon(img, name, speaking, selected));
			s.label->setToolTip(name);
		}
		membersBox_->setVisible(!members.isEmpty());
	}

	void updateScenes(const QJsonObject &o)
	{
		QStringList names;
		for (const QJsonValue &v : o["scenes"].toArray())
			names << v.toString();
		const QString current = o["scene"].toString();
		if (names.contains(current) == false && !current.isEmpty())
			names << current;
		// 選ぶ途中（一覧が開いている間）は触らない
		if (scene_->view() && scene_->view()->isVisible())
			return;
		if (names == shownScenes_ && current == shownScene_)
			return;
		shownScenes_ = names;
		shownScene_ = current;
		scene_->clear();
		for (const QString &n : names)
			scene_->addItem(n, n);
		const int idx = current.isEmpty() ? -1 : scene_->findData(current);
		scene_->setCurrentIndex(idx);
	}

	void refresh()
	{
		const QJsonObject o = QJsonDocument::fromJson(QByteArray(dvo_snapshot_json())).object();
		const QString st = o["status"].toString();
		if (status_->text() != st)
			status_->setText(st);
		const bool configured = o["configured"].toBool();
		if (first_) {
			first_ = false;
			// 設定済みなら接続設定も手順も閉じておく。未設定なら、どちらも自動で開く
			setBodyVisible(true);
			setConnVisible(!configured);
			setGuideVisible(!configured);
		}
		configured_ = configured;
		locked_->setVisible(!configured);
		displayBox_->setVisible(configured);
		sceneBox_->setVisible(configured);
		if (!displayLoaded_) {
			// 最初の1回だけ、保存してあるモードを写す（欄の中身は syncPicture が整える）
			displayLoaded_ = true;
			individual_ = o["display_mode"].toString() == QStringLiteral("individual");
			syncing_ = true;
			modeIndividual_->setChecked(individual_);
			modeShared_->setChecked(!individual_);
			syncing_ = false;
			shownDisplayKey_.clear();
		}
		const QString savedText = configured ? QStringLiteral("保存してあります。入れ直して「保存してつなぐ」を押すと、上書きします。")
						     : QStringLiteral("まだ保存されていません。");
		if (saved_->text() != savedText)
			saved_->setText(savedText);
		lastMembers_ = o["members"].toArray();
		syncPicture();
		updateScenes(o);
	}
};

} // namespace

// 名前を、指定色の文字＋縁取りの RGBA（アルファ乗算済み）にする。OBS の画面スレッドから呼ばれる。
// 日本語・絵文字は Qt の文字の代わり選びに任せる。幅が max_w を超える時は「…」で省略する。
// 返す領域は次の呼び出しまで有効。
extern "C" const unsigned char *dvo_render_name(const char *utf8, int fontPx, int maxW, const char *color, const char *outlineColor, int outlinePx, int *outW, int *outH)
{
	static QByteArray buf;
	QString text = QString::fromUtf8(utf8).simplified();
	if (text.isEmpty() || fontPx < 1)
		return nullptr;
	QFont f = QApplication::font();
	f.setPixelSize(fontPx);
	f.setBold(true);
	const QFontMetrics fm(f);
	const int outline = qBound(0, outlinePx, 10);
	QColor fillColor(QString::fromUtf8(color));
	if (!fillColor.isValid())
		fillColor = Qt::white;
	QColor edgeColor(QString::fromUtf8(outlineColor));
	if (!edgeColor.isValid())
		edgeColor = Qt::black;
	const int pad = outline + 1;
	text = fm.elidedText(text, Qt::ElideRight, qMax(8, maxW - 2 * pad));
	const int tw = fm.horizontalAdvance(text);
	const int th = fm.height();
	QImage img(tw + 2 * pad, th + 2 * pad, QImage::Format_ARGB32_Premultiplied);
	img.fill(Qt::transparent);
	{
		QPainter p(&img);
		p.setRenderHint(QPainter::Antialiasing, true);
		p.setRenderHint(QPainter::TextAntialiasing, true);
		p.setFont(f);
		QPainterPath path;
		path.addText(pad, pad + fm.ascent(), f, text);
		if (outline > 0) {
			QPen pen(edgeColor, outline * 2.0, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin);
			p.strokePath(path, pen);
		}
		p.setPen(fillColor);
		p.drawText(pad, pad + fm.ascent(), text);
	}
	const QImage out = img.convertToFormat(QImage::Format_RGBA8888_Premultiplied);
	buf = QByteArray(static_cast<qsizetype>(out.width()) * out.height() * 4, 0);
	// 行の途中に詰め物が無いことを前提にせず、1行ずつ詰めて写す
	for (int y = 0; y < out.height(); ++y)
		memcpy(buf.data() + static_cast<qsizetype>(y) * out.width() * 4, out.constScanLine(y), static_cast<size_t>(out.width()) * 4);
	*outW = out.width();
	*outH = out.height();
	return reinterpret_cast<const unsigned char *>(buf.constData());
}

extern "C" void *dvo_dock_create()
{
	return static_cast<QWidget *>(new OverlayDock());
}
