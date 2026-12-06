// Discordボイスオーバーレイの設定ドック（Qt6 Widgets）。
// 画面の部品だけをここで作り、中身の処理は Rust 側の dvo_* 関数（dock.rs）に任せる。
// moc を使わないよう Q_OBJECT は使わず、接続はラムダで書く。

#include <QAbstractItemView>
#include <QApplication>
#include <QByteArray>
#include <QComboBox>
#include <QFrame>
#include <QGridLayout>
#include <QHash>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPainter>
#include <QPainterPath>
#include <QPixmap>
#include <QPushButton>
#include <QScrollArea>
#include <QStringList>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>
#include <vector>

extern "C" {
const char *dvo_snapshot_json();
const unsigned char *dvo_avatar_rgba(const char *url, int *w, int *h);
const char *dvo_save_credentials(const char *id, const char *secret);
const char *dvo_clear_credentials();
void dvo_set_scene(const char *name);
}

namespace {

const int kIconSize = 44;
const int kColumns = 6;

const char *kGuideHtml =
	"<p><b>Discordのアプリ登録のしかた</b>（最初の1回だけ・お金はかかりません）</p>"
	"<ol>"
	"<li>ブラウザで <a href=\"https://discord.com/developers/applications\">Discord Developer Portal</a> を開き、Discordのアカウントでログインします。</li>"
	"<li>右上の <b>New Application</b> を押します。名前は何でもかまいません（例：ボイスオーバーレイ）。規約にチェックして <b>Create</b> を押します。</li>"
	"<li>左の一覧から <b>OAuth2</b> を押します。</li>"
	"<li><b>Client ID</b> の <b>Copy</b> を押し、下の「Client ID」の欄に貼り付けます。</li>"
	"<li><b>Client Secret</b> の <b>Reset Secret</b> を押します。確認が出たら <b>Yes, do it!</b> を押し、表示された文字列を下の「Client Secret」の欄に貼り付けます。"
	"この文字列は<b>一度しか表示されません</b>。見失ったら、もう一度 <b>Reset Secret</b> を押してください。</li>"
	"<li>同じ画面の <b>Redirects</b> で <b>Add Redirect</b> を押し、次の文字を入力します。<br><b>http://127.0.0.1</b></li>"
	"<li><b>Save Changes</b> を<b>必ず押します</b>。押し忘れると、あとで「Missing redirect_uri」というエラーで先に進めません。</li>"
	"<li>Discordのデスクトップアプリを起動したまま、下の <b>保存してつなぐ</b> を押します。Discordに許可の画面が出たら <b>認証</b> を押します。</li>"
	"</ol>";

QString fromUtf8(const char *s)
{
	return s ? QString::fromUtf8(s) : QString();
}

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
	QLabel *status_ = nullptr;
	QPushButton *toggle_ = nullptr;
	QWidget *membersBox_ = nullptr;
	QGridLayout *membersGrid_ = nullptr;
	QWidget *body_ = nullptr;
	QPushButton *guideBtn_ = nullptr;
	QLabel *guide_ = nullptr;
	QLineEdit *clientId_ = nullptr;
	QLineEdit *secret_ = nullptr;
	QLabel *saved_ = nullptr;
	QLabel *message_ = nullptr;
	QComboBox *scene_ = nullptr;

	struct Slot {
		QLabel *label = nullptr;
		QString key;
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

		auto *page = new QWidget();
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

		// 畳める部分
		body_ = new QWidget();
		auto *b = new QVBoxLayout(body_);
		b->setContentsMargins(0, 0, 0, 0);
		b->setSpacing(6);

		guideBtn_ = new QPushButton(QStringLiteral("Discordアプリ登録の案内を見る"));
		b->addWidget(guideBtn_);
		guide_ = new QLabel(QString::fromUtf8(kGuideHtml));
		guide_->setTextFormat(Qt::RichText);
		guide_->setWordWrap(true);
		guide_->setOpenExternalLinks(true);
		guide_->setTextInteractionFlags(Qt::TextBrowserInteraction);
		guide_->setMinimumWidth(0);
		guide_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		guide_->setVisible(false);
		b->addWidget(guide_);

		auto *line = new QFrame();
		line->setFrameShape(QFrame::HLine);
		line->setFrameShadow(QFrame::Sunken);
		b->addWidget(line);

		b->addWidget(new QLabel(QStringLiteral("Client ID")));
		clientId_ = new QLineEdit();
		clientId_->setPlaceholderText(QStringLiteral("数字だけの長い番号"));
		b->addWidget(clientId_);
		b->addWidget(new QLabel(QStringLiteral("Client Secret")));
		secret_ = new QLineEdit();
		secret_->setEchoMode(QLineEdit::Password);
		b->addWidget(secret_);

		saved_ = new QLabel();
		saved_->setWordWrap(true);
		saved_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		b->addWidget(saved_);

		auto *saveBtn = new QPushButton(QStringLiteral("保存してつなぐ"));
		b->addWidget(saveBtn);
		auto *clearBtn = new QPushButton(QStringLiteral("接続の情報を消す"));
		b->addWidget(clearBtn);
		message_ = new QLabel();
		message_->setWordWrap(true);
		message_->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		message_->setVisible(false);
		b->addWidget(message_);

		auto *line2 = new QFrame();
		line2->setFrameShape(QFrame::HLine);
		line2->setFrameShadow(QFrame::Sunken);
		b->addWidget(line2);

		auto *sceneLabel = new QLabel(QStringLiteral("参加者を並べるシーン"));
		b->addWidget(sceneLabel);
		scene_ = new QComboBox();
		scene_->setPlaceholderText(QStringLiteral("（まだ決まっていません）"));
		scene_->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
		scene_->setMinimumContentsLength(8);
		b->addWidget(scene_);
		auto *sceneNote = new QLabel(QStringLiteral("変えると、いま並んでいる人は新しいシーンに移ります。"));
		sceneNote->setWordWrap(true);
		sceneNote->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		b->addWidget(sceneNote);

		root->addWidget(body_);
		root->addStretch(1);

		// 操作
		QObject::connect(toggle_, &QPushButton::clicked, this, [this]() { setBodyVisible(!body_->isVisible()); });
		QObject::connect(guideBtn_, &QPushButton::clicked, this, [this]() { setGuideVisible(!guide_->isVisible()); });
		QObject::connect(saveBtn, &QPushButton::clicked, this, [this]() { onSave(); });
		QObject::connect(clearBtn, &QPushButton::clicked, this, [this]() { onClear(); });
		QObject::connect(scene_, &QComboBox::activated, this, [this](int index) {
			const QString name = scene_->itemData(index).toString();
			if (name.isEmpty())
				return;
			dvo_set_scene(name.toUtf8().constData());
			shownScene_ = name;
		});
	}

	void setBodyVisible(bool v)
	{
		body_->setVisible(v);
		toggle_->setText(v ? QStringLiteral("畳む") : QStringLiteral("開く"));
	}

	void setGuideVisible(bool v)
	{
		guide_->setVisible(v);
		guideBtn_->setText(v ? QStringLiteral("案内を閉じる") : QStringLiteral("Discordアプリ登録の案内を見る"));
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
		showMessage(QStringLiteral("保存しました。Discordにつないでいます。許可の画面が出たら「認証」を押してください。"), false);
	}

	void onClear()
	{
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
		setBodyVisible(true);
		setGuideVisible(true);
	}

	QImage avatarFor(const QString &url)
	{
		auto it = avatars_.find(url);
		if (it != avatars_.end())
			return it.value();
		int w = 0, h = 0;
		const unsigned char *p = dvo_avatar_rgba(url.toUtf8().constData(), &w, &h);
		if (!p || w <= 0 || h <= 0)
			return QImage();
		QImage img = QImage(p, w, h, w * 4, QImage::Format_RGBA8888_Premultiplied).copy();
		avatars_.insert(url, img);
		return img;
	}

	QPixmap makeIcon(const QImage &img, const QString &name, bool speaking)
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
			auto *l = new QLabel();
			l->setFixedSize(kIconSize, kIconSize);
			const int i = int(slots_.size());
			membersGrid_->addWidget(l, i / kColumns, i % kColumns);
			slots_.push_back({l, QString()});
		}
		for (int i = 0; i < members.size(); ++i) {
			const QJsonObject m = members[i].toObject();
			const QString name = m["name"].toString();
			const QString url = m["avatar_url"].toString();
			const bool speaking = m["speaking"].toBool();
			const QImage img = avatarFor(url);
			const QString key = m["id"].toString() + QLatin1Char('|') + (img.isNull() ? QStringLiteral("0") : QStringLiteral("1")) +
					    (speaking ? QStringLiteral("|s") : QStringLiteral("|q")) + name;
			Slot &s = slots_[size_t(i)];
			if (s.key == key)
				continue;
			s.key = key;
			s.label->setPixmap(makeIcon(img, name, speaking));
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
			// 設定が済んでいない時は、畳まずに案内も自動で開く
			setBodyVisible(!configured);
			setGuideVisible(!configured);
		}
		const QString savedText = configured ? QStringLiteral("保存してあります。入れ直して「保存してつなぐ」を押すと、上書きします。")
						     : QStringLiteral("まだ保存されていません。");
		if (saved_->text() != savedText)
			saved_->setText(savedText);
		updateMembers(o["members"].toArray());
		updateScenes(o);
	}
};

} // namespace

extern "C" void *dvo_dock_create()
{
	return static_cast<QWidget *>(new OverlayDock());
}
